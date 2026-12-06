// Application shell: instance and project selection, the flow fetch, keyboard
// handling and the inspector. The canvas itself lives in flow.js.

import { tr } from "./i18n.js";
import { FlowView, JOB_MARKS, addressOf, canvasFonts, measureEm } from "./flow.js";
import { api, apiPost, colName, escapeHTML, softBreak, holdSession } from "./api.js";
import { morph, morphPop, islandOf } from "./motion.js";
import { initSettings, isSettingsOpen } from "./settings.js";
import { initHome, isHomeOpen } from "./home.js";
import { initTheme, toggleTheme, onThemeChange, setStartTheme, onWipe } from "./theme.js";
import {
  initEditor, setEditorContext, openEditor, closeEditor, isEditorOpen, isEditorResultOpen, closeEditorResult, isLeaving, refreshVariables,
  renameInEditor,
} from "./editor.js";
import {
  initDatasetPanel, setDatasetContext, openDatasetPanel,
  closeDatasetPanel, isDatasetPanelOpen, renameInDatasetPanel,
} from "./dataset.js";
import { wireInlineRename } from "./rename.js";
import {
  initComposer, setComposerContext, openComposer, closeComposer,
  isComposerOpen, composerPreview, toggleInput, draftFor,
} from "./compose.js";
import {
  initRemovePanel, setRemoveContext, openRemovePanel, closeRemovePanel,
  isRemoveOpen, removePreview, toggleTarget, openRemoveFor, addTargets,
} from "./remove.js";
import {
  initMulti, setMultiContext, showMulti, hideMulti, isMultiOpen, multiIds,
  buildMulti, focusMultiZone, deleteMulti, storageMulti,
} from "./multi.js";
import {
  initStoragePanel, setStorageContext, openStorageFor, closeStoragePanel,
  isStorageOpen, toggleStorageTarget, addStorageTargets,
} from "./storage.js";
import {
  initZonePanel, setZoneContext, openZonePanel, closeZonePanel, isZonePanelOpen, openedZones,
} from "./zone.js";
import {
  initDiff, setDiffContext, compareWith, clearDiff, isDiffOn, diffStates, diffAgainst,
  isDiffPanelOpen, openDiffPanel, closeDiffPanel,
} from "./diff.js";
import {
  initChanges, setChangesContext, loadChanges, clearChanges, isChangesOn, changeStates,
  isChangesPanelOpen, openChangesPanel, closeChangesPanel,
} from "./changes.js";
import {
  initTiming, setTimingContext, loadTiming, clearTiming, isTimingOn,
  isTimingPanelOpen, openTimingPanel, closeTimingPanel,
  heatLevels, zoneHeat,
} from "./timing.js";
import {
  initPalette, openPalette, closePalette, isPaletteOpen, togglePalette, refreshPalette,
} from "./palette.js";
import { match as matchText } from "./fuzzy.js";
import { openShortcuts, toggleShortcuts, isShortcutsOpen, closeShortcuts } from "./shortcuts.js";
import { initTour, startTour, signal as tourSignal } from "./tour.js";
import {
  initScenarios, setScenariosContext, openScenariosPanel, closeScenariosPanel,
  isScenariosPanelOpen, clearCoverage, isCoveragePainted, loadScenarios, scenariosLoaded,
  openScenarioMap,
} from "./scenarios.js";
import {
  initScenario, setScenarioContext, openScenarioId, closeScenario, isScenarioOpen,
} from "./scenario.js";
import { initSlot, slotWidth, watchSlot } from "./slot.js";
import { initReference, openReference, closeReference, isReferenceOpen, refreshReference, shownReference } from "./reference.js";
import {
  initConsole, setConsoleContext, consoleInset, toggleConsole, isConsoleOpen, isConsoleResultOpen, closeConsoleResult, queryTable,
} from "./sqlconsole.js";
import { initLoading, startLoading, trackLoading } from "./loading.js";
import { ColumnView } from "./columns.js";
import { initStale, watchStale } from "./stale.js";
import { initPlaces, arrive, placeOf } from "./places.js";
import {
  initVariables, setVariablesContext, openVariablesPanel, closeVariablesPanel,
  dismissVariablesPanel, isVariablesOpen,
} from "./variables.js";
import { initDocs, setDocsContext, openDocsPanel, closeDocsPanel, dismissDocsPanel, isDocsOpen } from "./docs.js";
import { closeOnOutside } from "./dismiss.js";
import { defineLayers, closeTopLayer } from "./layers.js";
import { initWindow } from "./window.js";
import { wireCaseKeys } from "./codekeys.js";

const $ = (id) => document.getElementById(id);

const el = {
  instance: $("instance"),
  projectLabel: $("project-label"),
  searchBtn: $("search-btn"),
  searchKbd: $("search-kbd"),
  stats: $("stats"),
  fit: $("fit"),
  more: $("more-btn"),
  refresh: $("refresh"),
  theme: $("theme-btn"),
  lens: $("lens"),
  viewPill: $("view-pill"),
  viewPillText: $("view-pill-text"),
  pill: $("lineage-pill"),
  pillText: $("lineage-pill-text"),
  canvas: $("canvas"),
  overlay: $("overlay"),
  overlayIcon: $("overlay-icon"),
  overlayTitle: $("overlay-title"),
  overlayBody: $("overlay-body"),
  overlayHint: $("overlay-hint"),
  inspector: $("inspector"),
  inspKind: $("insp-kind"),
  inspName: $("insp-name"),
  inspFields: $("insp-fields"),
  inspOpen: $("insp-open"),
  inspEdit: $("insp-edit"),
  inspRun: $("insp-run"),
  inspSettings: $("insp-settings"),
  inspDelete: $("insp-delete"),
  compare: $("compare-btn"),
  timingBtn: $("timing-btn"),
  changesBtn: $("changes-btn"),
  zoneBox: $("zone-box"),
  inputsBox: $("inputs-box"),
  inputsList: $("inputs-list"),
  inputsAdd: $("inputs-add"),
  inputsDatasets: $("inputs-datasets"),
  inputsNote: $("inputs-note"),
  zoneSelect: $("zone-select"),
  zoneNewRow: $("zone-new-row"),
  zoneNew: $("zone-new"),
  zoneCreate: $("zone-create"),
  zoneEdit: $("zone-edit"),
  zoneNote: $("zone-note"),
  columns: $("insp-columns"),
  colCount: $("insp-col-count"),
  colList: $("insp-col-list"),
  inspClose: $("insp-close"),
  build: $("build"),
  buildNote: $("build-note"),
  jobsPill: $("jobs-pill"),
  jobsPillText: $("jobs-pill-text"),
  jobsSpinner: $("jobs-spinner"),
  jobsPanel: $("jobs-panel"),
  jobsList: $("jobs-list"),
  jobsClear: $("jobs-clear"),
  menu: $("menu"),
  jobPanel: $("job-panel"),
  jobTitle: $("job-title"),
  jobFields: $("job-fields"),
  jobBarFill: $("job-bar-fill"),
  jobActs: $("job-acts"),
  jobActsCount: $("job-acts-count"),
  jobFailure: $("job-failure"),
  jobFailureStep: $("job-failure-step"),
  jobFailureMsg: $("job-failure-msg"),
  jobFailureSrc: $("job-failure-src"),
  jobFailureLog: $("job-failure-log"),
  jobOpen: $("job-open"),
  jobIsolate: $("job-isolate"),
  jobClose: $("job-close"),
  jobRetry: $("job-retry"),
  legend: $("legend"),
  isolate: $("isolate-pill"),
  zoomIn: $("zoom-in"),
  zoomOut: $("zoom-out"),
  zoomLevel: $("zoom-level"),
  toast: $("toast"),
};

const state = {
  instances: [],
  instance: null,
  projects: [],
  project: null,
  flow: null,

  // Adjacency, both ways, rebuilt with each flow. The lineage walk needs it and
  // the payload does not carry it: edges arrive as a flat list.
  adj: { up: new Map(), down: new Map() },

  // The lineage currently on screen, as {id, dir}, or null. Kept so that
  // selecting another node can answer the same question about it rather than
  // making the user ask again.
  lineage: null,

  // What the palette lit on the flow and left there, or null: a text filter
  // as {query, kind, count}, and a column as {column, count} — the datasets
  // holding a column of that name. Kept so the pill can say what is lit and
  // the inspector can mark which column answered.
  filter: null,
  columnSearch: null,

  // The project's column index, as {byDataset, datasets, ...}, loaded on first
  // use and kept for the project it was loaded for. null until then.
  columns: null,
  // The column lineage on screen, { dataset, data }, or null; see openColumns.
  colLineage: null,
  columnsFor: null,

  // The objects currently shown on their own, or null. Isolating replaces the
  // flow on screen with a layout of just these, so it has to be remembered in
  // order to be undone.
  isolated: null,
  // The project's whole flow as last read, kept while a cut of it is on
  // screen so that leaving the cut needs no reading.
  wholeFlow: null,

  // The build whose DAG is currently the flow on screen, by id, or null. Set
  // alongside isolated, and what tells the poll to redraw the marks.
  jobView: null,

  // The build whose detail is open on the left, by id, or null.
  openJob: null,

  // Every build started from this window, newest first. Not one: a build takes
  // minutes, and the whole point of starting one is to carry on doing something
  // else while it runs.
  jobs: [],

  // The scenario whose coverage is lit on the flow, or null. It shares the
  // matches' channel with the lineage and the filters, so the pill needs to know
  // which one owns it.
  scenarioLit: null,

  // Why the scenarios could not be read, or null. The palette asks for them at
  // every keystroke while it does not have them: without remembering the
  // failure, an endpoint in error would be asked again at every letter.
  scenariosError: null,

  // What the inspector shows beyond the flow — each dataset's metrics, each
  // object's line in the build history — for the whole project, read once
  // right after the flow: a Map by flow id, or null while it is being read.
  // detailsError is why it could not be, said in the panel rather than left
  // as lines that never come.
  details: null,
  detailsError: null,
  // detailsOne holds the objects asked for one by one while that reading is
  // still under way: a click answers in one round trip instead of waiting
  // for the thousandth dataset. By flow id: undefined while asked, an empty
  // object when there is nothing to say about it.
  detailsOne: new Map(),

  // The last code search, as {q, res, loading, error}, or null. Kept because
  // the palette asks its source again on every keystroke and the answer to
  // this one comes from the server: without somewhere to land, an arriving
  // result would have nowhere to be shown.
  codeSearch: null,

  // The critical path currently lit, as a list of refs, or null. It is lit with
  // the same mechanism as a lineage — it is the same kind of answer — so it has
  // to be cleared alongside one.
  critical: null,

  // Nodes by id. The flow arrives as a list and three different questions here
  // need to resolve an id to its kind.
  nodeById: new Map(),
  // Tracks the newest request so a slow response for a project the user has
  // already navigated away from cannot overwrite the current view.
  requestSeq: 0,
};

const view = new FlowView(el.canvas);
// The column lineage of a dataset, on its own canvas over this one; see
// "the column lineage" below.
const columns = new ColumnView($("columns"), view);
const colEl = {
  pill: $("columns-pill"),
  lost: $("columns-lost"),
  panel: $("columns-lost-panel"),
  body: $("columns-lost-body"),
  close: $("columns-lost-close"),
  card: $("col-card"),
};
// A click on the canvas reshapes the right-hand panel: see motion.js.
view.transition = morph;
// A lane's name sets its width, which the server computes: see layout/lanes.go.
view.onLaneRenamed = () => loadFlow(state.project);

// ---- overlay states ----

function showOverlay(title, body, { hint = "", spinner = false, error = false } = {}) {
  // The landing page sits above the overlay, so anything the overlay has to say —
  // a load in progress, or a key that stopped working after a settings change —
  // would otherwise be announced behind it.
  home.hide();
  el.overlayTitle.textContent = title;
  el.overlayBody.textContent = body || "";
  el.overlayHint.textContent = hint || "";
  el.overlayIcon.className = "overlay-icon" + (error ? " error" : "");
  el.overlayIcon.innerHTML = spinner
    ? '<div class="spinner"></div>'
    : error
    ? iconAlert()
    : iconFlow();
  el.overlay.classList.add("visible");
}

function hideOverlay() {
  el.overlay.classList.remove("visible");
}

// goHome is the only way the landing page is opened from here, because showing it
// and clearing the overlay have to happen together: "Flow vide" left behind the
// home screen would come back the moment a project was chosen.
function goHome() {
  closeReference();
  hideOverlay();
  home.show();
}

function iconFlow() {
  return `<svg width="19" height="19" viewBox="0 0 20 20" fill="none">
    <rect x="1.5" y="3" width="5" height="4.5" rx="1.3" stroke="currentColor" stroke-width="1.3"/>
    <rect x="1.5" y="12.5" width="5" height="4.5" rx="1.3" stroke="currentColor" stroke-width="1.3"/>
    <rect x="13" y="7.8" width="5" height="4.5" rx="1.3" stroke="currentColor" stroke-width="1.3"/>
    <path d="M6.5 5.25h3.2c1 0 1.5.6 1.5 1.6v1.4M6.5 14.75h3.2c1 0 1.5-.6 1.5-1.6v-1.4"
          stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>
  </svg>`;
}

function iconAlert() {
  return `<svg width="19" height="19" viewBox="0 0 20 20" fill="none">
    <circle cx="10" cy="10" r="7.4" stroke="currentColor" stroke-width="1.4"/>
    <path d="M10 6.2v4.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
    <circle cx="10" cy="13.6" r="0.9" fill="currentColor"/>
  </svg>`;
}

let toastTimer = null;
let serverGone = false;
function toast(message, isError = false) {
  // Once the server has stopped, every later failure is that one again, and
  // its notice is the only thing left worth reading: it is never replaced.
  if (serverGone) return;
  el.toast.textContent = message;
  el.toast.className = "toast" + (isError ? " error" : "");
  el.toast.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.toast.hidden = true; }, 3600);
}

holdSession(() => {
  toast(tr("The local server stopped: start Legato again to go on.", "Le serveur local s'est arrêté : relancez Legato pour continuer."), true);
  clearTimeout(toastTimer);
  serverGone = true;
});

// ---- boot ----

// boot takes the project to open, if one was named on the command line. It is
// a parameter rather than global state because boot() is also what runs after a
// settings change that invalidated the current instance, and that rerun should
// land on the landing page rather than reopening a project the user has moved on
// from.
async function boot({ project = "", object = "", instance = "" } = {}) {
  // Without a project to open, the landing page is the first thing on screen
  // and the listing fades in under it; the overlay's wheel is for a flow.
  if (project) showOverlay(tr("Connecting to the instances…", "Connexion aux instances…"), "", { spinner: true });
  try {
    // The page came with the listing, but only the first boot may use it: a
    // rerun follows a settings change, which is exactly what makes it stale.
    const data = window.LEGATO_INSTANCES || await api("/api/instances");
    window.LEGATO_INSTANCES = null;
    state.instances = data.instances || [];
    if (!state.instances.length) {
      showOverlay(tr("No instance configured", "Aucune instance configurée"), tr("Add your DSS instance in the settings.", "Ajoutez votre instance DSS dans les réglages."), {
        hint: tr("Open the settings with Ctrl+, or the icon at the top right.", "Ouvrez les réglages avec Ctrl+, ou l'icône en haut à droite."),
        error: true,
      });
      return;
    }

    renderInstanceOptions();

    state.defaultInstance = data.default;
    // An address names the instance it was made on: coming back to a project
    // on the default one, when it was on the other, would be a different flow.
    const usable = state.instances.find((i) => i.name === instance && i.hasKey)
      || state.instances.find((i) => i.name === data.default && i.hasKey)
      || state.instances.find((i) => i.hasKey);
    if (!usable) {
      showOverlay(
        tr("No API key available", "Aucune clé d'API disponible"),
        tr("No configured instance has a usable key.", "Aucune instance configurée n'a de clé utilisable."),
        { hint: tr("Fill it in the settings (Ctrl+,), or export LEGATO_<INSTANCE>_API_KEY.", "Renseignez-la dans les réglages (Ctrl+,), ou exportez LEGATO_<INSTANCE>_API_KEY."), error: true }
      );
      return;
    }
    state.instance = usable.name;
    el.instance.value = usable.name;
    // Set here and not only in loadFlow: the instance view can be opened from
    // the landing page, before any project has been — or after one failed to,
    // and every panel it can open writes somewhere.
    setPanelContexts(null);

    if (!project) {
      home.setContext({ instance: state.instance, projects: [], me: null, loading: true });
      goHome();
    }
    const listing = loadProjects();
    // A key already spelled the way DSS spells them is opened alongside the
    // listing rather than after it: the listing is a round trip to the
    // instance that the flow does not need. Its failing then costs the landing
    // page and the palette, not a flow that has opened.
    if (project && project === project.toUpperCase()) {
      listing.catch((err) => toast(tr(`Unreadable project list: ${err.message}`, `Liste des projets illisible : ${err.message}`), true));
      await openProjectFlow(project, object);
      return;
    }
    await listing;
    if (project) {
      // Match the project list case-insensitively: DSS keys are uppercase, and
      // `legato flow myproj` should open the flow rather than 404 on a shift key.
      const match = state.projects.find((p) => p.projectKey.toLowerCase() === project.toLowerCase());
      // An unmatched key is still opened, so the failure names the project the
      // user asked for instead of silently dropping it.
      await openProjectFlow(match ? match.projectKey : project, object);
      return;
    }
    // The landing page replaces what used to be an overlay telling the user to go
    // and open the project picker — an empty state standing in for a home screen.
    if (!isHomeOpen()) goHome();
  } catch (err) {
    home.setContext({ loading: false });
    showOverlay("Connexion impossible", err.message, { hint: err.hint, error: true });
  }
}

function renderInstanceOptions() {
  el.instance.innerHTML = "";
  for (const inst of state.instances) {
    const opt = document.createElement("option");
    opt.value = inst.name;
    // Flagging a missing key in the picker itself avoids a confusing failure one
    // click later.
    opt.textContent = inst.name + (inst.hasKey ? "" : tr(" (key missing)", " (clé manquante)"));
    opt.disabled = !inst.hasKey;
    el.instance.append(opt);
  }
  if (state.instance) el.instance.value = state.instance;
}

// afterSettingsSaved re-reads the instance list without disturbing a flow that is
// already on screen. Rerunning boot() would drop the user back on the empty state
// for what may have been a one-character edit to the GitLab URL.
async function afterSettingsSaved() {
  const data = await api("/api/instances");
  state.instances = data.instances || [];

  const stillUsable = state.instances.some((i) => i.name === state.instance && i.hasKey);
  if (!stillUsable) {
    state.project = null;
    state.flow = null;
    await boot();
    return;
  }
  renderInstanceOptions();
  await loadProjects();
}

async function loadProjects() {
  const data = await api("/api/projects", { instance: state.instance });
  state.projects = data.projects || [];
  home.setContext({ instance: state.instance, projects: state.projects, me: data.me || null, loading: false });
}

// setPanelContexts tells every panel which instance and project it is looking
// at.
//
// One function because the instance half of that pair is what a panel *writes*
// to, and a panel left holding a stale one saves a recipe to the wrong DSS.
// This used to be six calls inside loadFlow, which was safe only as long as a
// flow could not reach the screen any other way — and the instance view does.
function setPanelContexts(projectKey) {
  const ctx = { instance: state.instance, project: projectKey };
  // The failure belonged to the project being left: we start again from a flow
  // read, so from an instance that answers.
  state.scenariosError = null;
  // And what the inspector had read belonged to the flow being left.
  state.details = null;
  state.detailsError = null;
  state.detailsOne = new Map();
  setEditorContext(ctx);
  setConsoleContext(ctx);
  setDatasetContext(ctx);
  setVariablesContext(ctx);
  setDocsContext(ctx);
  setComposerContext(ctx);
  setRemoveContext(ctx);
  setMultiContext(ctx);
  setStorageContext(ctx);
  setZoneContext(ctx);
  setDiffContext(ctx);
  setTimingContext(ctx);
  setChangesContext(ctx);
  setScenariosContext(ctx);
  setScenarioContext({ ...ctx, dssURL: () => instanceURL() });
}

// instanceURL is the base of the instance currently selected, for the deep
// links panels build themselves.
function instanceURL() {
  const inst = state.instances.find((i) => i.name === state.instance);
  return inst ? inst.url.replace(/\/$/, "") : "#";
}

// `keep` is for a reload the editor asked for and stays open across — a
// recipe renamed: its buffer is still the work, and `select` is the id the
// selection had to move to.
async function loadFlow(projectKey, { refresh = false, keep = null } = {}) {
  const seq = ++state.requestSeq;
  // Refreshing is how you find out what changed — losing your place in the
  // process is the opposite of what it was for. It matters most right after a
  // build, which refreshes on your behalf: the object whose state you were
  // watching would otherwise be the one thing you can no longer see.
  const wasSelected = keep?.select ?? (projectKey === state.project ? view.selected?.id : null);
  // And the selection of several, which is what a batch zone move reloads the
  // flow in the middle of: the next action is usually on the same set.
  const wasMulti = projectKey === state.project ? multiIds() : [];
  // A reload of the flow on screen — after a rename, a zone change, a build —
  // brings the view back to where it was rather than fitting the whole project
  // again: the object being worked on stays under the eye. Another project is
  // a new picture, and is fitted.
  const wasAt = projectKey === state.project && state.flow ? view.anchor() : null;
  // The storage panel outlives a reload of its own project — a partial write
  // reloads the flow and stays to say what did not go — and nothing else.
  if (projectKey !== state.project) closeStoragePanel();
  state.project = projectKey;
  // Loading a whole flow ends any view that was a cut of one — or, for the
  // instance view, a flow made of several.
  setPanelContexts(projectKey);
  dropColumns();
  state.isolated = null;
  state.jobView = null;
  view.setJobStates(null);
  // The window title already names the project, but a native window without a
  // visible title bar — or several windows side by side — makes it unreadable:
  // the label in the bar answers "which project is this" where the eye already is.
  document.title = `${projectKey} — Legato`;
  el.projectLabel.textContent = projectKey;
  el.projectLabel.title = projectKey;
  el.projectLabel.hidden = false;
  // A flow of this project already on screen is a picture to keep, not one to
  // cover: the new one morphs over it when it comes back. A wheel over the
  // canvas for leaving an isolation or a refresh cut the work in two.
  if (!wasAt) showOverlay(`Chargement de ${projectKey}…`, "", { spinner: true });

  try {
    // The fonts first: the cards' width is computed from the names' width, and
    // measuring with the fallback font would ask the server for cards sized for a
    // font that will not be shown. It is one wait, once, already over by the
    // second flow.
    await canvasFonts();
    const flow = await api("/api/flow", {
      instance: state.instance,
      project: projectKey,
      refresh: refresh ? "1" : "",
      // The names' width in the font this window really has: that is what the
      // server gives a card the size of its name with.
      em: String(measureEm()),
    });
    // A superseded response is discarded rather than rendered.
    if (seq !== state.requestSeq) return;

    state.flow = flow;
    state.wholeFlow = flow;
    arrive({ instance: state.instance, project: projectKey });
    // Does this instance return the build state? It is a fact about the whole flow
    // and not about an object: either DSS returns it, or it returns it for nobody.
    // Computed here once rather than at each selection, and read by the inspector
    // to say the absence instead of hiding it.
    state.flowHasStates = (flow.nodes || []).some((n) => n.state);
    state.adj = buildAdjacency(flow);
    state.nodeById = new Map((flow.nodes || []).map((n) => [n.id, n]));
    startLoading(state.instance, projectKey);
    watchStale(state.instance, projectKey);
    loadDetails(projectKey, seq);
    preloadScenarios(seq);
    preloadColumns(projectKey, seq);
    renderPill();
    // A comparison is an answer about one project on one pair of instances, and
    // it stops being true the moment any of the three changes. The durations are
    // about one project's history, and go the same way.
    clearDiff();
    clearTiming();
    clearChanges();
    closeRemovePanel();
    // A composition belongs to the project it was started in: its inputs are
    // that project's datasets, and carrying them into another one would offer to
    // create a recipe reading objects that are not there.
    closeComposer();
    state.lineage = null;
    if (state.columnsFor !== columnsKey(projectKey)) {
      state.columns = null;
      state.columnsFor = null;
    }
    // The same project again: its cards travel to their new places rather
    // than the picture being swapped (see FlowView.setData).
    view.setData(flow, { frame: !wasAt, morph: !!wasAt });
    if (wasAt) view.restoreAnchor(wasAt);
    renderStats(flow.stats);
    renderLegend();
    if (!keep) closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeInspector();
    // Recorded on success only, so a project that failed to open never becomes a
    // suggestion on the landing page.
    home.remember(projectKey);

    if (!flow.nodes.length) {
      showOverlay(tr("Empty flow", "Flow vide"), tr(`${projectKey} holds no object.`, `${projectKey} ne contient aucun objet.`));
    } else {
      hideOverlay();
    }
    state.filter = null;
    state.columnSearch = null;
    view.setMatches(null);
    if (wasSelected && state.nodeById.has(wasSelected)) view.select(wasSelected);
    // Selecting shows the inspector, which the editor sits in front of.
    if (keep && isEditorOpen()) {
      el.inspector.hidden = true;
      state.editorNode = state.nodeById.get(keep.select) || state.editorNode;
    }
    const kept = wasMulti.filter((id) => state.nodeById.has(id));
    if (kept.length > 1) setSelection(kept);
    tourSignal("flow");
  } catch (err) {
    if (seq !== state.requestSeq) return;
    // The flow on screen is still the project's last reading, and a better
    // thing to leave there than an error page.
    if (wasAt) toast(tr(`Flow not reloaded: ${err.message}`, `Flow non rechargé : ${err.message}`), true);
    else showOverlay(tr("Loading impossible", "Chargement impossible"), err.message, { hint: err.hint, error: true });
  }
}

// refreshStates is the reload a build asks for when it ends, which nobody
// asked for in the moment: loadFlow closes the editor, the panels and the
// inspector and drops a filter or a comparison, and a build ending under a
// recipe being edited asked to close it. A build changes how fresh the objects
// are and nothing of the flow's shape, so when the new reading has the same
// objects and links, their states are written into the flow on screen and
// everything else stays as it is. A shape that did change is a new picture,
// and goes through loadFlow.
async function refreshStates(projectKey) {
  const seq = state.requestSeq;
  const shown = state.flow;
  let flow;
  try {
    flow = await api("/api/flow", {
      instance: state.instance,
      project: projectKey,
      refresh: "1",
      em: String(measureEm()),
    });
  } catch (err) {
    // The flow on screen is still a reading of the project; only its states
    // are behind, and saying so is enough.
    if (seq === state.requestSeq) toast(tr(`States not read again: ${err.message}`, `États non relus : ${err.message}`), true);
    return;
  }
  // Anything that replaced the flow meanwhile — another project, an
  // isolation, a reload — read it after this build ended, or will.
  if (seq !== state.requestSeq || state.flow !== shown || state.isolated) return;
  if (!sameShape(shown, flow)) {
    loadFlow(projectKey);
    return;
  }
  const fresh = new Map(flow.nodes.map((n) => [n.id, n]));
  for (const n of shown.nodes) {
    const f = fresh.get(n.id);
    n.state = f.state;
    n.lastBuilt = f.lastBuilt;
    n.details = f.details;
  }
  shown.stats = flow.stats;
  state.flowHasStates = shown.nodes.some((n) => n.state);
  view.statesChanged();
  renderStats(flow.stats);
  renderLegend();
  // The activity the build left in the project's feed is not someone else's
  // work: the stale pill counts from now.
  watchStale(state.instance, projectKey);
  loadDetails(projectKey, seq);
}

function sameShape(a, b) {
  if (!a || !b || a.nodes.length !== b.nodes.length || a.edges.length !== b.edges.length) return false;
  const ids = new Set(a.nodes.map((n) => n.id));
  if (!b.nodes.every((n) => ids.has(n.id))) return false;
  const edges = new Set(a.edges.map((e) => e.from + "\u0000" + e.to));
  return b.edges.every((e) => edges.has(e.from + "\u0000" + e.to));
}

function renderStats(s) {
  if (!s) { el.stats.textContent = ""; return; }
  // Marked by how much each one is worth keeping when the bar runs out of room:
  // the counts that matter are how much there is and how it is wired, and the
  // rest goes first. The CSS does the dropping, by width.
  const parts = [
    tr(`<span class="stat"><b>${s.nodeCount}</b> objects</span>`, `<span class="stat"><b>${s.nodeCount}</b> objets</span>`),
    tr(`<span class="stat"><b>${s.edgeCount}</b> links</span>`, `<span class="stat"><b>${s.edgeCount}</b> liens</span>`),
    tr(`<span class="stat stat-minor"><b>${s.layerCount}</b> levels</span>`, `<span class="stat stat-minor"><b>${s.layerCount}</b> niveaux</span>`),
  ];
  if (s.zoneCount) parts.push(`<span class="stat stat-minor"><b>${s.zoneCount}</b> zones</span>`);
  // Surfacing the timing is not vanity: it is the claim this tool makes, and
  // showing it lets the user see when DSS itself is the slow part. One figure
  // in the bar — the wait — and its two halves on hover: « 4 ms API · 0 ms
  // layout » written out in full was the widest thing up there, and read as a
  // debug line.
  const timing = s.cached
    ? `<span class="stat stat-timing cached">cache</span>`
    : tr(`<span class="stat stat-timing" title="DSS read ${s.fetchMs} ms · layout ${s.layoutMs} ms">${s.fetchMs + s.layoutMs} ms</span>`, `<span class="stat stat-timing" title="Lecture DSS ${s.fetchMs} ms · mise en page ${s.layoutMs} ms">${s.fetchMs + s.layoutMs} ms</span>`);
  // No separators written here: the dot is drawn by the CSS between two counts
  // that are both showing, so a count the bar had to drop does not leave its
  // dot behind.
  el.stats.innerHTML = parts.join("") + timing;
}

// ---- columns ----
//
// The column index comes from the dataset listing the flow already reads, and
// the server keeps it while answering the flow. It is asked for right after the
// flow rather than inside it — it weighs as much as the flow, and the flow is
// what has to draw first — so that a dataset's columns are in the inspector at
// the first click instead of arriving after it.

function columnsKey(projectKey) {
  return state.instance + "/" + projectKey;
}

// The one reading in flight, shared: the preload, the inspector and the
// palette may all ask within the same second.
let columnsReading = null;

// The index is asked for by project rather than assumed to be the window's: in
// the instance view the dataset under the cursor belongs to whichever project
// owns it, and reading the current project's schemas for it would answer about
// a different table that happens to share a name.
async function ensureColumns(projectKey = state.project, { reload = false } = {}) {
  if (!projectKey) return null;
  const key = columnsKey(projectKey);
  if (!reload && state.columns && state.columnsFor === key) return state.columns;
  if (columnsReading?.key === key) return columnsReading.promise;

  const promise = api("/api/columns", { instance: state.instance, project: projectKey })
    .then((data) => {
      const byDataset = new Map();
      for (const d of data.datasets || []) byDataset.set(d.name, d.columns || []);
      state.columns = { ...data, byDataset };
      state.columnsFor = key;
      return state.columns;
    })
    .finally(() => {
      if (columnsReading?.promise === promise) columnsReading = null;
    });
  columnsReading = { key, promise };
  return promise;
}

// preloadColumns takes the index the flow load just made, on every load: a
// flow re-read after a save or a creation comes with a fresh index, and the one
// the page holds would otherwise outlive it. The old one stays on screen until
// the new one lands. A failure is left to whoever asks next, who reads again
// and says so where it is asked.
function preloadColumns(projectKey, seq) {
  ensureColumns(projectKey, { reload: true }).then(() => {
    if (seq !== state.requestSeq) return;
    if (view.selected && !el.inspector.hidden) renderColumnList(view.selected);
    refreshPalette();
  }, () => {});
}

// ---- searching the code ----
//
// The palette finds an object by its name. This finds it by what is written
// inside it — the table nobody has finished migrating off, the filter on a
// status code, the join everyone copy-pasted — across every project of the
// instance at once, which is a question DSS cannot be asked at all.
//
// The server holds the index and does the matching; here there is only the
// asking. The first query on an instance starts the index and comes back with
// part of it, so the notice says how far it has got and the query is asked
// again as it fills.

// MAX_CODE_POLLS bounds the re-asking. An index that stops growing — because
// the instance went away, or because the fill was cancelled — would otherwise
// be asked every 1.2 s for as long as the window is open, and the answer would
// never change.
const MAX_CODE_POLLS = 60;

function runCodeSearch(q, polls = 0) {
  if (state.codeSearch && state.codeSearch.q === q) return;
  state.codeSearch = { q, loading: true, res: null, error: null };
  api("/api/search/code", { instance: state.instance, q })
    .then((res) => {
      // A slower answer to an older query must not replace a newer one.
      if (!state.codeSearch || state.codeSearch.q !== q) return;
      state.codeSearch = { q, loading: false, res, error: null };
      refreshPalette();
      // While the index is still filling, the same query is worth asking again:
      // the answer grows. Once it is whole — or once nobody is looking, or once
      // the ceiling is reached — asking again would only repeat it.
      //
      // Not conditioned on read < total: a freshly installed index reports
      // 0 of 0 until the fill has been told what to read, and treating that as
      // "finished growing" stops the polling before it ever starts.
      if (res.progress.done || polls >= MAX_CODE_POLLS) return;
      setTimeout(() => {
        if (!isPaletteOpen()) return;
        if (state.codeSearch && state.codeSearch.q === q) {
          state.codeSearch = null;
          runCodeSearch(q, polls + 1);
        }
      }, 1200);
    })
    .catch((err) => {
      if (!state.codeSearch || state.codeSearch.q !== q) return;
      state.codeSearch = { q, loading: false, res: null, error: err.message };
      refreshPalette();
    });
}

// codeNotice is what the palette shows instead of rows: while the index is
// being built, and while it is incomplete, in both cases naming the number
// rather than a spinner — "sur 412 recipes lues" is the difference between an
// empty answer and an empty answer you can trust.
function codeNotice(cs) {
  if (cs.error) return cs.error;
  if (cs.loading) return tr("Reading the instance's code…", "Lecture du code de l'instance…");
  const p = cs.res.progress;
  if (p.done) return null;
  // Total not yet known: the index exists but has not been told what to read.
  if (p.total === 0) return tr("Reading the instance's code…", "Lecture du code de l'instance…");
  if (p.read >= p.total) return null;
  return tr(`Indexing: ${p.read} of ${p.total} recipes read…`, `Indexation en cours : ${p.read} recipes sur ${p.total} lues…`);
}

// revealRef opens whatever a code hit points at, from wherever the window is:
// the object may be in the flow on screen, in the instance view under its long
// name, or in a project that is not loaded at all.
function revealRef(ref, project, name) {
  for (const id of [ref, state.project === project ? name : null]) {
    if (id && state.nodeById.has(id)) {
      view.select(id);
      view.centerOn(id);
      return Promise.resolve(state.nodeById.get(id));
    }
  }
  // Not in the flow on screen: it lives in a project this window is not
  // showing, so the window goes there.
  return openProjectFlow(project, name);
}

// datasetsWithColumn is what the column search lights: the graph can only say
// which *dataset* answered, which is why the inspector marks the column that
// did.
function datasetsWithColumn(column) {
  const want = column.toLowerCase();
  const hits = new Set();
  for (const [dataset, columns] of state.columns?.byDataset || []) {
    if (columns.some((c) => (c.name || "").toLowerCase() === want)) hits.add(dataset);
  }
  return hits;
}

// lightCodeHits puts the search's answer on the flow. The hits are named the
// instance's way, PROJECTKEY.name, and a project's own flow names its objects
// without the prefix — so both spellings are tried, and whichever the flow on
// screen uses is the one that lights.
function lightCodeHits(res) {
  const hits = new Set();
  for (const hit of res.hits || []) {
    if (state.nodeById.has(hit.ref)) hits.add(hit.ref);
    else if (state.project === hit.project && state.nodeById.has(hit.name)) hits.add(hit.name);
  }
  state.lineage = null;
  state.critical = null;
  state.columnSearch = null;
  state.scenarioLit = null;
  state.filter = { query: res.query, kind: "code", count: hits.size };
  view.setMatches(hits);
  view.zoomToMatches();
  renderPill();
  if (hits.size < res.matched) {
    // The gap is the point: the rest are in projects this flow does not hold,
    // and a count that quietly shrank would read as fewer matches rather than
    // as a narrower picture.
    toast(tr(`${hits.size} lit here of ${res.matched} in the instance — the instance view shows them all.`, `${hits.size} allumées ici sur ${res.matched} dans l'instance — la vue instance les montre toutes.`));
  }
}

// showColumnSearch lights every dataset holding the column and frames them —
// the answer the palette gives to `:montant`.
function showColumnSearch(column) {
  const hits = datasetsWithColumn(column);
  state.lineage = null;
  state.critical = null;
  state.filter = null;
  state.scenarioLit = null;
  state.columnSearch = { column, count: hits.size };
  view.setMatches(hits);
  view.zoomToMatches();
  renderColumnList(view.selected);
  renderPill();
}

// filterNodes is the text filter of the flow: every object whose name, id or
// subtype the palette would list for the query, narrowed to one kind when the
// palette was. The same matcher as the list, typos included, so what lights
// is what was on screen a moment ago — minus the scattered-letters tier, which
// ranks fine in a list and lights half the flow as a set.
function filterNodes(q, kind) {
  const hits = new Set();
  if (!q) return hits;
  for (const n of state.flow?.nodes || []) {
    if (kind && n.kind !== kind) continue;
    for (const text of [n.name, n.id, n.subType || ""]) {
      const m = matchText(text, q);
      if (m.score > 0 && m.tier !== "scattered") { hits.add(n.id); break; }
    }
  }
  return hits;
}

// showFilter leaves the palette's query on the flow: what matched stays lit and
// framed after the palette has closed, which is what makes a search over a
// hundred `sinistres_*` objects navigation rather than a list.
function showFilter(q, kind) {
  const hits = filterNodes(q, kind);
  state.lineage = null;
  state.critical = null;
  state.columnSearch = null;
  state.filter = { query: q, kind, count: hits.size };
  view.setMatches(hits);
  view.zoomToMatches();
  renderColumnList(view.selected);
  renderPill();
}

// renderColumnList fills the inspector's column list for a dataset, waiting for
// the index if it has not landed yet. The node is captured so that a selection
// that changed while the request was in flight does not get someone else's
// columns.
async function renderColumnList(node) {
  if (!node || node.kind !== "dataset" || node.foreign) {
    el.columns.hidden = true;
    return;
  }
  const address = addressOf(node, state.project);
  if (!state.columns || state.columnsFor !== columnsKey(address.project)) {
    try {
      // No project to ask — and therefore no index — reads the same as a
      // failed read here: no list, and the rest of the inspector unaffected.
      if (!(await ensureColumns(address.project))) {
        el.columns.hidden = true;
        return;
      }
    } catch {
      // No index, no list. The rest of the inspector is still worth showing.
      el.columns.hidden = true;
      return;
    }
    if (view.selected?.id !== node.id) return;
  }

  // The index is keyed by the name the project knows, which is the bare one.
  const columns = state.columns.byDataset.get(address.name) || [];
  el.columns.hidden = false;
  el.colCount.textContent = String(columns.length);

  const q = state.columnSearch ? state.columnSearch.column.toLowerCase() : "";
  el.colList.innerHTML = columns.length
    ? columns
        .map((c) => {
          const name = c.name || "";
          return `<li class="${q && name.toLowerCase() === q ? "match" : ""}">` +
            `<span class="col-name">${softBreak(colName(name))}</span>` +
            `<span class="col-type">${escapeHTML(c.type || "")}</span></li>`;
        })
        .join("")
    : tr(`<li><span class="col-name">Unknown schema</span></li>`, `<li><span class="col-name">Schéma inconnu</span></li>`);
}

// ---- lineage ----
//
// The flow already knows what feeds what; lineage is only that question asked
// out loud. The walk is a breadth-first sweep over the edges in one direction,
// and "les deux" is the union of the two one-directional walks from the same
// node — deliberately not a walk over the undirected graph, which would drag in
// everything that merely shares an ancestor and light up half the project.

function buildAdjacency(flow) {
  const up = new Map();
  const down = new Map();
  for (const e of flow.edges || []) {
    if (!down.has(e.from)) down.set(e.from, []);
    down.get(e.from).push(e.to);
    if (!up.has(e.to)) up.set(e.to, []);
    up.get(e.to).push(e.from);
  }
  return { up, down };
}

// A lineage is the union of the two directed walks from the object — not a
// walk of the undirected graph, which would bring back everything that shares
// an ancestor. With `within`, a zone id, the walk does not step out of it: the
// lineage of what that zone holds of the object, not of the project. It still
// names the tables of other zones that the zone's recipes read or write —
// the dotted shortcuts drawn beside them — as the last stop of each branch.
// Not a recipe of another zone: its shortcut stands in that zone, not this one.
function walkLineage(startId, within) {
  const seen = new Set([startId]);
  for (const side of ["up", "down"]) {
    const adj = state.adj[side];
    const queue = [startId];
    while (queue.length) {
      for (const next of adj.get(queue.pop()) || []) {
        if (seen.has(next)) continue;
        if (within !== undefined) {
          const far = state.nodeById.get(next);
          if ((far?.zone || "") !== within) {
            if (far && far.kind !== "recipe") seen.add(next);
            continue;
          }
        }
        seen.add(next);
        queue.push(next);
      }
    }
  }
  return seen;
}

// walkLineages is the union of every object's lineage: what a selection of
// several depends on and feeds, as one set.
function walkLineages(ids) {
  const all = new Set();
  for (const id of ids) for (const hit of walkLineage(id)) all.add(hit);
  return all;
}

// How selecting an object answers.
//
// "What does this depend on, and what depends on it" is the question the click
// was already standing in for, so it is asked straight away rather than on
// request, always both ways. One direction at a time was offered and dropped:
// it was a third state to keep in mind for a question nobody asked on its own,
// and the half it hid was usually the half that mattered. Then the off switch
// went too: a lineage that can be dismissed while the object stays selected is
// a selection that sometimes answers and sometimes doesn't, and nothing says
// which. It lasts exactly as long as the selection — the way out is to select
// something else, or nothing.

// showLineage is the explicit ask — the L key, or the menu entry. It frames
// what the selection lit and says how much, which a lineage that came with the
// selection deliberately does not: see the select handler.
function showLineage() {
  if (isMultiOpen()) {
    lightSelectionLineage(multiIds(), { announce: true });
    tourSignal("lineage");
    return;
  }
  if (isZonePanelOpen()) {
    const boxes = state.flow?.zones || [];
    lightZoneLineage(openedZones().map((id) => boxes.find((z) => (z.id || "") === id)).filter(Boolean),
      { announce: true });
    tourSignal("lineage");
    return;
  }
  const node = view.selected;
  if (!node || state.jobView) {
    clearLineage();
    return;
  }
  state.scenarioLit = null;
  state.lineage = { id: node.id };
  const count = view.setMatches(walkLineage(node.id), { origins: [node.id] });
  view.zoomToMatches();
  // The text filter and the lineage both own the match set; whichever is asked
  // for last wins, and a pill still naming the other would misexplain what is
  // lit on screen.
  state.filter = null;
  state.columnSearch = null;
  renderPill();
  toast(tr(`${count - 1} object(s) upstream and downstream of ${node.name}`, `${count - 1} objet(s) en amont et en aval de ${node.name}`));
  tourSignal("lineage");
}

// lightSelectionLineage does for a selection of several what a click does for
// one: it lights the lineage of all of
// them at once — the objects outside it grey out exactly as they do around a
// single selection. Nothing is reframed unless it was asked for in so many
// words.
function lightSelectionLineage(ids, { announce = false } = {}) {
  if (state.jobView) {
    clearLineage();
    return;
  }
  state.critical = null;
  state.filter = null;
  state.columnSearch = null;
  state.scenarioLit = null;
  state.lineage = { id: ids[0], ids: [...ids] };
  const count = view.setMatches(walkLineages(ids), { origins: ids });
  renderPill();
  if (announce) {
    view.zoomToMatches();
    toast(tr(`${count - ids.length} object(s) upstream and downstream of the ${ids.length} selected`, `${count - ids.length} objet(s) en amont et en aval des ${ids.length} sélectionnés`));
  }
}

function clearLineage() {
  if (!state.lineage) return;
  state.lineage = null;
  view.setMatches(null);
  renderPill();
}

// lightSelection gives the lineage back to whatever is selected. Something
// else may have held the match set — a filter, say — and once it is
// dismissed the selection is still there, and still owes its answer.
function lightSelection() {
  if (state.jobView) return;
  if (isMultiOpen()) {
    lightSelectionLineage(multiIds());
  } else if (isZonePanelOpen()) {
    const boxes = state.flow?.zones || [];
    lightZoneLineage(openedZones().map((id) => boxes.find((z) => (z.id || "") === id)).filter(Boolean));
  } else if (view.selected) {
    state.lineage = { id: view.selected.id };
    view.setMatches(walkLineage(view.selected.id), { origins: [view.selected.id] });
    renderPill();
  }
}

// What the lit lineage was asked about, as the pill names it. Inside an
// isolation it follows "lineage de", hence the article on a single zone.
function lineageSubject(inSentence = false) {
  const l = state.lineage;
  if (l.zones) return l.zones.length > 1 ? `${l.zones.length} zones` : tr(`${inSentence ? "the " : ""}zone ${l.zones[0]}`, `${inSentence ? "la " : ""}zone ${l.zones[0]}`);
  if (l.ids?.length > 1) return tr(`${l.ids.length} objects`, `${l.ids.length} objets`);
  const node = state.nodeById.get(l.id);
  return node ? node.name : l.id;
}

// renderPill keeps the canvas honest about what is lit. Both lineages and the
// text filter share one match set, so one pill describes whichever owns it.
function renderPill() {
  // Offered whenever isolating has something to work on, which since a lineage
  // is walked on demand means: any selection at all, or anything lit.
  el.isolate.hidden = state.isolated !== null || !!state.colLineage ||
    (!view.selected && (!view.matches || view.matches.size < 2));
  // One dataset is what opens into its columns; the view open already is
  // named by the pill, which is also its way out.
  colEl.pill.hidden = !!state.colLineage || view.selected?.kind !== "dataset" || !!view.selected?.foreign;
  renderColumnsLost();

  let text = "";
  // A lineage is the selection's answer, so it is read here and not dismissed
  // from here: the selection is what ends it.
  let fixed = false;
  if (state.colLineage) {
    const node = state.nodeById.get(state.colLineage.dataset);
    text = tr(`Columns · ${node ? node.name : state.colLineage.dataset} · ${state.colLineage.data.summary}`, `Colonnes · ${node ? node.name : state.colLineage.dataset} · ${state.colLineage.data.summary}`);
  } else if (state.jobView) {
    const job = state.jobs.find((j) => j.id === state.jobView);
    text = `Build · ${job ? job.targets.map((ref) => objectLabel(job, ref)).join(", ") : state.jobView}`;
  } else if (state.isolated) {
    // The isolated set is the frame, and a lineage lit inside it is what dims
    // part of that frame: without naming both, the pill would explain the
    // layout and leave the greyed cards unexplained.
    text = tr(`Isolated · ${state.isolated.length} objects`, `Isolé · ${state.isolated.length} objets`);
    if (state.lineage) text += ` · lineage de ${lineageSubject(true)}`;
  } else if (state.critical) {
    text = tr(`Longest path · ${state.critical.length} objects`, `Chemin le plus long · ${state.critical.length} objets`);
  } else if (state.lineage) {
    text = `Lineage · ${lineageSubject()}`;
    fixed = true;
  } else if (state.scenarioLit) {
    const n = state.scenarioLit.count;
    const objets = tr(`${n} object${n > 1 ? "s" : ""}`, `${n} objet${n > 1 ? "s" : ""}`);
    text = state.scenarioLit.kind === "orphans"
      ? tr(`No scenario · ${objets}`, `Aucun scénario · ${objets}`)
      : state.scenarioLit.kind === "step"
      ? `${state.scenarioLit.name} · ${objets}`
      : tr(`Scenario ${state.scenarioLit.name} · ${objets}`, `Scénario ${state.scenarioLit.name} · ${objets}`);
  } else if (state.columnSearch) {
    text = tr(`Column ${colName(state.columnSearch.column)} · ${state.columnSearch.count} datasets`, `Colonne ${colName(state.columnSearch.column)} · ${state.columnSearch.count} datasets`);
  } else if (state.filter) {
    text = tr(`« ${state.filter.query} » · ${state.filter.count} objects`, `« ${state.filter.query} » · ${state.filter.count} objets`);
  }
  el.pill.hidden = !text;
  el.pill.classList.toggle("lens-static", fixed);
  el.pill.tabIndex = fixed ? -1 : 0;
  setPillLabel(text, fixed);

  // The painted view — durations, comparison, changes — is named by its own
  // list's title, which already says what it counts. It is the state the flow
  // is in whether or not that list is open, so its way out is here and not
  // only in the list.
  const painted = paintedView();
  el.viewPill.hidden = !painted;
  el.viewPillText.textContent = painted ? painted.label : "";
  syncLens();
}

// paintedView is the view that has taken over every card, if one has: the three
// exclude each other, so at most one answers.
function paintedView() {
  if (isTimingOn()) return { label: $("timing-title").textContent, clear: clearTiming };
  if (isDiffOn()) return { label: $("diff-title").textContent, clear: clearDiff };
  if (isChangesOn()) return { label: $("changes-title").textContent, clear: clearChanges };
  return null;
}

// syncLens hides the box on the canvas once none of its parts has anything to
// say, so an empty frame never sits over the flow.
function syncLens() {
  el.lens.hidden = el.viewPill.hidden && el.pill.hidden && el.isolate.hidden &&
    colEl.pill.hidden && colEl.lost.hidden;
}

// How many characters of the end are kept when a name has to be cut. Enough for
// the suffix that distinguishes these names from each other —
// `_prepared_for_comparison`, `_par_agence` — and no more.
const PILL_TAIL = 15;

// setPillLabel writes the pill's text so that a long name is cut **in the
// middle** rather than at the end.
//
// It is the rule this window already applies to the same names on the canvas,
// and for the same reason: `syn_t_gds_tr_input_data_sharing_list_prepared_for_
// comparison` shares its beginning with everything around it, and the half that
// tells it apart is the one an ellipsis at the end throws away.
//
// Done with two spans rather than by measuring: the first takes the room that is
// left and ellipsises, the second never shrinks. The browser does the arithmetic,
// so it stays right through a window resize without anything listening for one.
function setPillLabel(text, fixed) {
  el.pill.title = !text ? "" : fixed ? text : tr(`${text} — click to clear (Esc)`, `${text} — cliquer pour effacer (Échap)`);
  const cut = text.length - PILL_TAIL;
  if (text.length <= 34 || cut <= 0) {
    el.pillText.textContent = text;
    return;
  }
  el.pillText.innerHTML =
    `<span class="pill-head">${escapeHTML(text.slice(0, cut))}</span>` +
    `<span class="pill-tail">${escapeHTML(text.slice(cut))}</span>`;
}

function clearHighlight() {
  state.lineage = null;
  state.critical = null;
  state.filter = null;
  state.columnSearch = null;
  state.scenarioLit = null;
  view.setMatches(null);
  lightSelection();
  renderColumnList(view.selected);
  renderPill();
}

el.viewPill.addEventListener("click", () => paintedView()?.clear());

el.pill.addEventListener("click", () => {
  if (state.colLineage) leaveColumns();
  else if (state.isolated) leaveIsolation();
  else clearHighlight();
});

// ---- building ----
//
// The one thing this window asks DSS to *do*. Three actions rather than a
// mode: they are not three ways of being in the same state, they are three
// different amounts of compute. The widest of them can run for hours on a real
// project, so it arms first and runs on the second click — a modal for it would
// be heavier than the thing it guards, and no confirmation at all would make
// the cheapest mistake in the window the most expensive one.

const STATE_WORDS = {
  built: tr("Up to date", "À jour"),
  out_of_date: tr("Out of date", "Périmé"),
  empty: tr("Never built", "Jamais construit"),
  failed: tr("Last build failed", "Dernier build en échec"),
};

const BUILD_WORDS = {
  NON_RECURSIVE_FORCED_BUILD: tr("this object", "cet objet"),
  RECURSIVE_BUILD: tr("what is missing upstream", "ce qui manque en amont"),
  RECURSIVE_FORCED_BUILD: tr("all of upstream", "tout l'amont"),
};

// since puts a build time in the terms anyone actually reads it in.
function since(ms) {
  const seconds = Math.max(0, (Date.now() - ms) / 1000);
  const minutes = seconds / 60;
  if (minutes < 1) return tr("just now", "à l'instant");
  if (minutes < 60) return tr(`${Math.round(minutes)} min ago`, `il y a ${Math.round(minutes)} min`);
  const hours = minutes / 60;
  if (hours < 24) return tr(`${Math.round(hours)} h ago`, `il y a ${Math.round(hours)} h`);
  const days = Math.round(hours / 24);
  return days === 1 ? tr("yesterday", "hier") : tr(`${days} days ago`, `il y a ${days} jours`);
}

// buildability answers why a build may or may not be started, in the same terms
// the server does — the button and the refusal have to agree.
function buildability(node) {
  const inst = state.instances.find((i) => i.name === state.instance);
  if (inst && !inst.writable) {
    return [false, tr(`Instance ${inst.name} is read-only: builds there are started by scenarios.`, `L'instance ${inst.name} est en lecture seule : les builds s'y déclenchent par scénario.`)];
  }
  if (node.foreign) {
    return [false, tr(`${node.name} belongs to project ${node.foreign}: build it from there.`, `${node.name} appartient au projet ${node.foreign} : à construire depuis là.`)];
  }
  if (node.kind === "recipe") return [true, tr("Builds what this recipe writes.", "Construit ce que cette recipe écrit.")];
  if (node.kind === "dataset" || node.kind === "managed_folder" ||
      node.kind === "saved_model" || node.kind === "model_evaluation_store") {
    return [true, ""];
  }
  return [false, tr(`DSS cannot build an object of type ${node.kind.replace(/_/g, " ")}.`, `DSS ne sait pas construire un objet de type ${node.kind.replace(/_/g, " ")}.`)];
}

function renderBuild(node) {
  disarmBuild();
  const [can, why] = buildability(node);
  el.build.hidden = false;
  for (const btn of el.build.querySelectorAll(".build-btn")) btn.disabled = !can;
  setBuildNote(why, "");
}

function setBuildNote(text, kind) {
  el.buildNote.hidden = !text;
  el.buildNote.textContent = text;
  el.buildNote.className = "build-note" + (kind ? " " + kind : "");
}

// The armed state says so in the button's own label rather than only in a
// colour: a red border is a warning, and "Confirmer" is an instruction. It also
// expires — an armed button left on screen while someone reads the note is a
// trap the next click springs, and the cost of re-arming is one click.
const ARM_TIMEOUT = 6000;
let armTimer = null;

function armBuild(btn, node) {
  disarmBuild();
  btn.dataset.armed = "true";
  btn.dataset.label = btn.textContent;
  btn.textContent = tr("Confirm", "Confirmer");
  // Worded for both ways in: the button is clicked, the shortcut is pressed, and
  // the note is the same note.
  setBuildNote(tr(`Will rebuild all upstream of ${node.name}, up to date or not. Confirm to start.`, `Reconstruira tout l'amont de ${node.name}, à jour ou non. Confirmez pour lancer.`), "failed");
  armTimer = setTimeout(() => {
    disarmBuild();
    setBuildNote("", "");
  }, ARM_TIMEOUT);
}

function disarmBuild() {
  clearTimeout(armTimer);
  armTimer = null;
  for (const btn of el.build.querySelectorAll(".build-btn")) {
    if (btn.dataset.label) btn.textContent = btn.dataset.label;
    btn.removeAttribute("data-label");
    btn.removeAttribute("data-armed");
  }
}

el.build.addEventListener("click", (e) => {
  const btn = e.target.closest(".build-btn");
  if (!btn || btn.disabled) return;
  const node = view.selected;
  if (!node) return;

  // Only the one that rebuilds what is already fine asks twice. It arms here
  // rather than opening a modal — a dialog would be heavier than the thing it
  // guards — and it is deliberately not offered in the context menu, where
  // there is nowhere to arm and the click would be one away from a mistake.
  if (btn.dataset.mode === "RECURSIVE_FORCED_BUILD" && btn.dataset.armed !== "true") {
    armBuild(btn, node);
    return;
  }
  disarmBuild();
  runBuild(btn.dataset.mode, node);
});

// buildSelected is the keyboard's way in. It refuses out loud rather than doing
// nothing: a shortcut that silently does not fire is indistinguishable from one
// that does not exist.
function buildSelected(mode) {
  if (isMultiOpen()) {
    buildMulti(mode);
    return;
  }
  const node = view.selected;
  if (!node) {
    toast(tr("Select an object to build.", "Sélectionnez un objet à construire."));
    return;
  }
  runBuild(mode, node);
}

// forcedBuildSelected arms the widest build, then runs it on a second press.
//
// It arms the panel's own button rather than keeping a state of its own, so that
// what the keyboard did is visible where the same action lives — and so the
// second press and a second click are the same press.
function forcedBuildSelected() {
  if (isMultiOpen()) {
    buildMulti("RECURSIVE_FORCED_BUILD");
    return;
  }
  const node = view.selected;
  if (!node) {
    toast(tr("Select an object to build.", "Sélectionnez un objet à construire."));
    return;
  }
  const [can, why] = buildability(node);
  if (!can) {
    toast(why);
    return;
  }
  // The editor may be covering the inspector; the button has to be on screen for
  // the armed state to mean anything.
  morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    el.inspector.hidden = false;
  });
  const btn = el.build.querySelector('.build-btn[data-mode="RECURSIVE_FORCED_BUILD"]');
  if (!btn) return;
  if (btn.dataset.armed === "true") {
    disarmBuild();
    runBuild("RECURSIVE_FORCED_BUILD", node);
    return;
  }
  armBuild(btn, node);
  toast(tr(`Alt+B again to rebuild all upstream of ${node.name}`, `Alt+B à nouveau pour tout reconstruire en amont de ${node.name}`));
}

async function runBuild(mode, node) {
  const [can, why] = buildability(node);
  if (!can) {
    toast(why);
    return;
  }
  setBuildNote(tr(`Starting the build of ${BUILD_WORDS[mode]}…`, `Démarrage du build de ${BUILD_WORDS[mode]}…`), "running");
  try {
    const named = await startBuild(mode, [node.id]);
    setBuildNote(tr(`Build of ${named} started.`, `Build de ${named} lancé.`), "running");
  } catch (err) {
    setBuildNote(err.message, "failed");
    toast(err.message);
  }
}

// startBuild asks for one job over the objects named, and follows it. One job
// and not one per object, whatever their number: that is how DSS runs a build
// of several things, and a batch that came back as twenty jobs could not be
// watched, or relaunched, as the one decision it was.
async function startBuild(mode, ids) {
  const res = await apiPost("/api/build", {
    instance: state.instance,
    project: state.project,
    objects: ids,
    mode,
  });
  const job = {
    id: res.jobId,
    instance: state.instance,
    project: state.project,
    mode,
    // What was asked for, kept beside what DSS answered: the targets are the
    // objects a job writes, and relaunching means asking the same question
    // again — which is the nodes that were picked, not their outputs.
    refs: [...ids],
    targets: res.targets || [],
    state: "RUNNING",
    done: false,
    failed: false,
    at: Date.now(),
  };
  // What DSS answered, in the flow's own spelling: an instance that prefixes
  // its objects with the project key answers with the prefix, and the canvas
  // knows the cards by the names the graph gave them.
  job.targets = job.targets.map((ref) => flowRef(job, ref));
  state.jobs.unshift(job);
  renderJobs();
  const named = job.targets.length > 4
    ? tr(`${job.targets.length} objects`, `${job.targets.length} objets`)
    : job.targets.map((ref) => objectLabel(job, ref)).join(", ");
  // The schemas brought up to date on the way in, and the ones that could not
  // be: said with the build, since a failure that follows is explained by them.
  const schema = [];
  if (res.schemaUpdated?.length) schema.push(tr(`schema updated: ${res.schemaUpdated.join(", ")}`, `schéma mis à jour : ${res.schemaUpdated.join(", ")}`));
  if (res.schemaNotes?.length) schema.push(res.schemaNotes.join(" ; "));
  toast(tr(`Build started: ${named}${schema.length ? ` — ${schema.join(" — ")}` : ""}`, `Build lancé : ${named}${schema.length ? ` — ${schema.join(" — ")}` : ""}`));
  watchJob(job);
  return named;
}

// watchJob asks DSS how one build is going until it stops going. The interval
// is loose on purpose: a build takes minutes at best, and polling it harder
// would only make the instance answer the same thing more often.
// How many times in a row asking about a job may fail before this window gives
// up watching it. The build itself is unaffected — it is running on the
// instance, not here — so giving up means losing sight of it, not losing it.
const JOB_POLL_RETRIES = 4;

async function watchJob(job) {
  try {
    const res = await api("/api/job", { instance: job.instance, project: job.project, job: job.id });
    if (!state.jobs.includes(job)) return;
    job.errors = 0;
    job.error = "";
    job.state = res.state || job.state;
    job.finished = res.finished || 0;
    job.total = res.total || 0;
    // Through the flow's own names on the way in, so that everything after this
    // — the panel, the canvas, the isolated build — works on refs the flow
    // recognises rather than on whatever spelling the instance used.
    job.activities = (res.activities || []).map((a) => ({ ...a, target: flowRef(job, a.target) }));
    // What the instance did not say about this build, kept as it was said. A
    // recursive build whose steps came back empty looks exactly like one that
    // has not started, and this is the difference.
    job.note = res.note || "";
    if (state.jobView === job.id) applyJobStates();
    if (!res.done) {
      renderJobs();
      setTimeout(() => watchJob(job), 3000);
      return;
    }
    job.done = true;
    job.failed = res.failed;
    job.failure = res.failure || null;
    renderJobs();
    if (job.failed) {
      const why = failureLine(job);
      toast(tr(`Build failed: ${job.targets.map((ref) => objectLabel(job, ref)).join(", ")}${why ? ` — ${why}` : ""}`, `Build en échec : ${job.targets.map((ref) => objectLabel(job, ref)).join(", ")}${why ? ` — ${why}` : ""}`));
      if (view.selected && job.targets.includes(view.selected.id)) {
        setBuildNote(why ? tr(`The build failed: ${why}`, `Le build a échoué : ${why}`) : tr("The build failed.", "Le build a échoué."), "failed");
      }
      return;
    }
    toast(tr(`Build finished: ${job.targets.map((ref) => objectLabel(job, ref)).join(", ")}`, `Build terminé : ${job.targets.map((ref) => objectLabel(job, ref)).join(", ")}`));
    // The inspector stays open across the refresh below, and « started » would
    // outlive the build it was about.
    if (view.selected && job.targets.includes(view.selected.id)) setBuildNote(tr("Build finished.", "Build terminé."), "");
    // The flow's states have just stopped being true; the server dropped its
    // cache when the job finished, so this is a real refetch.
    //
    // Except when something is isolated on screen. Reloading would replace it
    // with the whole project — throwing away a view the user asked for, to
    // refresh states they are not currently looking at. They get the fresh flow
    // when they leave, which is the moment it starts mattering again.
    if (state.project === job.project && !state.isolated) refreshStates(job.project);
  } catch (err) {
    if (!state.jobs.includes(job)) return;
    // Not a failure. The build is running on the instance whatever this window
    // can or cannot ask about it, and calling it failed sends someone looking
    // for a problem that is not there — which is exactly what this did.
    job.errors = (job.errors || 0) + 1;
    job.error = err.message;
    if (job.errors < JOB_POLL_RETRIES) {
      renderJobs();
      setTimeout(() => watchJob(job), 3000);
      return;
    }
    job.watching = false;
    job.state = "SUIVI INTERROMPU";
    renderJobs();
    toast(tr(`Build tracking lost: ${err.message}`, `Suivi du build perdu : ${err.message}`));
  }
}

// ---- following builds ----
//
// A build outlasts the panel it was started from, so its progress cannot live
// there. It goes in the chrome, beside the other thing that says what the window
// is currently doing, and the objects being written are marked on the canvas —
// which is the answer to "where is the work happening" that a list cannot give.

function runningJobs() {
  return state.jobs.filter((j) => !j.done && j.watching !== false);
}

// flowRef maps a name DSS used for an object onto the name this flow uses for
// it.
//
// The two do not always agree: some instances prefix an object with its own
// project key — `SIA_GB2K.int_v_core_t_contrats` — in a job's steps, in the flow
// graph, or in one and not the other. The server reconciles them when it still
// has the flow at hand, and this is the half that always can: the graph on
// screen is right here, and it is the only thing that can say what an object is
// called in the picture the user is looking at.
//
// A name that matches nothing is left exactly as DSS spelled it: it may well be
// an object this flow does not hold.
function flowRef(job, ref) {
  if (!ref || job.project !== state.project) return ref;
  if (state.nodeById.has(ref)) return ref;
  const prefix = job.project + ".";
  if (ref.startsWith(prefix) && state.nodeById.has(ref.slice(prefix.length))) {
    return ref.slice(prefix.length);
  }
  if (state.nodeById.has(prefix + ref)) return prefix + ref;
  return ref;
}

// objectLabel is how an object is written in the window: the short name the flow
// gives it, and the raw reference only when the flow does not hold it.
//
// Not `label`: jobRow already has a local `label` for the state it prints, and a
// function shadowed by a string in the one place that calls it most is a
// "label is not a function" thrown inside a render, swallowed by the caller's
// own try, and a build that silently stopped being followed.
function objectLabel(job, ref) {
  const node = job.project === state.project ? state.nodeById.get(ref) : null;
  return (node && node.name) || ref;
}

// writing is what a job is putting on disk right now, by name.
function writing(job) {
  return (job.activities || [])
    .filter((a) => !a.done && a.state === "RUNNING")
    .map((a) => a.target)
    .filter(Boolean);
}

// jobState is a job's state in the window's own words. DSS's raw state is
// English and upper case, and passed through it read as a log line in a French
// panel — "running" in the job's detail, beside fields that were all French.
function jobState(j) {
  if (j.watching === false) return tr("tracking lost", "suivi perdu");
  if (j.done) return j.failed ? tr("failed", "en échec") : tr("succeeded", "réussi");
  return tr("running", "en cours");
}

// failureLine is why a job failed, in one line. All of the message and not its
// first line: a database's error says what is wrong on the second one.
function failureLine(j) {
  return (j.failure?.message || "").split("\n").map((l) => l.trim()).filter(Boolean).join(" — ");
}

// jobRow says how far a build has got and what it is at, and why it failed
// when it has. The rest — the whole log, the timings — is what the job's own
// page in DSS is for, and is not worth building a second, worse copy of here.
function jobRow(j) {
  const lost = j.watching === false;
  const kind = j.failed ? "failed" : j.done ? "done" : "running";
  const label = !lost && j.total ? `${j.finished}/${j.total}` : jobState(j);
  const pct = j.total ? Math.round((j.finished / j.total) * 100) : j.done ? 100 : 0;
  const now = writing(j);
  const line = lost
    ? tr(`This build is still running on the instance: ${j.error}`, `Ce build tourne toujours sur l'instance : ${j.error}`)
    : j.done
    ? (j.failed ? (failureLine(j) ? tr(`Failed: ${failureLine(j)}`, `En échec : ${failureLine(j)}`) : tr("Failed", "En échec")) : tr("Succeeded", "Réussi"))
    : now.length
    ? tr(`Running: ${now.map((ref) => objectLabel(j, ref)).join(", ")}`, `En cours : ${now.map((ref) => objectLabel(j, ref)).join(", ")}`)
    : j.note
    // Short here, in full in the panel: the row has one line, and "Starting…"
    // said forever about a build whose steps will never arrive is a lie the
    // width of the list.
    ? tr(`Steps not detailed by the instance`, `Étapes non détaillées par l'instance`)
    : tr(`Starting…`, `Démarrage…`);
  return `<li class="jobs-item" data-state="${kind}" data-job="${escapeHTML(j.id)}">
    <div class="jobs-line">
      <span class="jobs-targets">${escapeHTML(j.targets.map((ref) => objectLabel(j, ref)).join(", "))}</span>
      <span class="jobs-state">${escapeHTML(label)}</span>
    </div>
    <div class="jobs-now">${escapeHTML(line)}</div>
    <div class="jobs-bar"><span style="width:${pct}%"></span></div>
    <div class="jobs-actions">
      ${placeable(j) ? `<button class="jobs-flow" type="button">${tr("See on the flow", "Voir sur le flow")}</button>` : ""}
      <a class="jobs-link" href="${escapeHTML(jobURL(j))}" target="_blank" rel="noopener">${tr("Open in DSS", "Ouvrir dans DSS")}</a>
    </div>
  </li>`;
}

// placeable is whether a job can be laid out on the flow that is on screen.
//
// The cheap half of what jobGraph checks, and deliberately not a call to it:
// this runs for every job on every poll, and building a contracted DAG to
// decide whether to draw a button would be the most expensive thing in the
// list. jobGraph is exact and runs once, when the button is pressed.
function placeable(job) {
  return job.project === state.project &&
    (job.activities || []).some((a) => a.target && state.nodeById.has(a.target));
}

// jobURL is the job's own page on the instance, where its activities, their
// logs and their timings live.
function jobURL(job) {
  const inst = state.instances.find((i) => i.name === job.instance);
  if (!inst) return "#";
  return `${inst.url.replace(/\/$/, "")}/projects/${encodeURIComponent(job.project)}/jobs/${encodeURIComponent(job.id)}/`;
}

function renderJobs() {
  const running = runningJobs();
  el.jobsPill.hidden = state.jobs.length === 0;
  el.jobsSpinner.hidden = running.length === 0;
  // Once nothing runs, the pill says how the last build ended — the one you are
  // waiting on. It used to count every failure still in the list, so a build
  // fixed and relaunched went on showing red until the list was cleared.
  const last = state.jobs[0];
  const lost = !running.length && last?.watching === false;
  el.jobsPill.dataset.state = running.length ? "running" : lost ? "lost" : last?.failed ? "failed" : "done";
  el.jobsPillText.textContent = running.length
    ? `${running.length} build${running.length > 1 ? "s" : ""}`
    : lost
    ? "build : suivi perdu"
    : last?.failed
    ? tr("build failed", "build en échec")
    : tr("build succeeded", "build réussi");

  if (state.openJob) renderJobPanel();

  el.jobsList.innerHTML = state.jobs.length
    ? state.jobs.map(jobRow).join("")
    : tr(`<li class="jobs-empty">No build started from this window.</li>`, `<li class="jobs-empty">Aucun build lancé depuis cette fenêtre.</li>`);

  // What is being written, marked where it is. A build with dependencies walks
  // through a dozen objects on its way to the one that was asked for, and the
  // flow showing which one it is at is the part a list cannot do.
  const building = new Set();
  for (const j of running) {
    if (j.project !== state.project) continue;
    const now = writing(j);
    for (const ref of now.length ? now : j.targets) building.add(ref);
  }
  view.setBuilding(building);
}

// The builds list opens out of its pill and folds back into it.
function setJobsPanel(open) {
  morphPop(el.jobsPill, el.jobsPanel, open, () => {
    el.jobsPanel.hidden = !open;
    el.jobsPill.setAttribute("aria-expanded", String(open));
  });
}

el.jobsPill.addEventListener("click", () => setJobsPanel(el.jobsPanel.hidden));

el.jobsClear.addEventListener("click", () => {
  state.jobs = runningJobs();
  if (!state.jobs.some((j) => j.id === state.openJob)) closeJobPanel();
  renderJobs();
  if (!state.jobs.length) setJobsPanel(false);
});

// Clicking a build frames what it is writing: the list says what is happening,
// the flow says where.
el.jobsList.addEventListener("click", (e) => {
  // The link to DSS is a link; it is not a request to open anything here.
  if (e.target.closest(".jobs-link")) return;
  const item = e.target.closest(".jobs-item");
  if (!item) return;
  setJobsPanel(false);

  // Straight to the flow, without the detail panel on the way. The list is
  // where you are when you want to know what a build is doing, and the shape of
  // it is an answer to that — making it reachable only from a panel you have to
  // open first put a step between the question and the answer.
  const job = state.jobs.find((j) => j.id === item.dataset.job);
  if (job && e.target.closest(".jobs-flow")) {
    isolateJob(job);
    return;
  }
  openJobPanel(item.dataset.job);
});

// ---- isolating ----
//
// Dimming and isolating answer two different questions. Dimming says where a
// path runs through the project, and keeps every object where it was. Isolating
// says what the path is, and to do that it has to throw the rest away — on a
// real project a lineage is a hundred cards apart with everything between them
// greyed, and no amount of dimming makes that readable.
//
// So this is not a filter over the picture on screen: the server lays the
// subset out on its own, as a flow in its own right, zones included. Coming
// back is instant because the whole project never left its cache.

// isolationSet is what isolating throws the rest of the project away for.
//
// **A lineage isolates both ways.** Isolating asks "what is this path", and a
// path has two ends: what this object is built from, and what is built from
// it. So one is walked from the selection when nothing is lit at all.
//
// What is never widened is a match set that is not a lineage: a code search, a
// filter, the critical path. Those were asked for in so many
// words, and isolating exactly them is the point.
function isolationSet() {
  const node = view.selected;
  const lit = view.matches;
  if (!node) return { ids: [...(lit || [])], lineage: false };
  if (!lit || lit.size < 2) {
    // walkLineage rather than showLineage: isolating is not the moment to
    // reframe the view, and showLineage zooms.
    return { ids: [...walkLineage(node.id)], lineage: true };
  }
  // Whether what was already lit is a lineage decides whether it can be lit
  // again on the other side of the isolation: a set that is a path lights up
  // as one, a set of unrelated matches does not.
  return { ids: [...lit], lineage: state.lineage !== null };
}

async function enterIsolation() {
  const { ids, lineage } = isolationSet();
  if (ids.length < 2) {
    toast(tr("Nothing to isolate: select an object, or light a lineage or a search.", "Rien à isoler : sélectionnez un objet, ou allumez un lineage ou une recherche."));
    return;
  }
  const keep = view.selected?.id;
  // The scale you were reading at. Isolating takes away what is not on the
  // path; it is not a request to be shown the path from far away, and fitting
  // a fresh layout to the viewport is exactly that — you look at a card, press
  // a key, and land three zoom levels out.
  const scale = view.scale;
  try {
    const flow = await apiPost("/api/subflow", {
      instance: state.instance,
      project: state.project,
      only: ids,
      em: String(measureEm()),
    });
    state.isolated = ids;
    state.jobView = null;
    view.setJobStates(null);

    const landing = keep && (flow.nodes || []).some((n) => n.id === keep);
    adoptFlow(flow, { frame: !landing, morph: true });
    if (landing) {
      view.select(keep);
      view.centerOn(keep, scale);
      // And the path is lit again on the new layout. adoptFlow cleared it —
      // the ids are the same but the flow is not — and without this the edges
      // sit there unanimated until L is pressed, which is a key to be
      // told something you just asked for.
      if (lineage) {
        state.lineage = { id: keep };
        view.setMatches(walkLineage(keep), { origins: [keep] });
        renderPill();
      }
    }
    toast(tr(`${ids.length} objects isolated`, `${ids.length} objets isolés`));
  } catch (err) {
    toast(err.message);
  }
}

function leaveIsolation() {
  if (!state.isolated) return;
  state.isolated = null;
  state.jobView = null;
  view.setJobStates(null);
  // The whole flow comes back at once from the last reading, the cut's cards
  // travelling to their places in it; the reading behind it only morphs again
  // if the project moved meanwhile — a build that ended while isolated is not
  // reloaded for.
  const whole = state.wholeFlow;
  if (whole && whole.projectKey === state.project) {
    const at = view.anchor();
    const keep = view.selected?.id;
    adoptFlow(whole, { morph: true });
    view.restoreAnchor(at);
    if (keep && state.nodeById.has(keep)) view.select(keep);
  }
  loadFlow(state.project);
}

// ---- the column lineage ----
//
// A dataset opened into its columns, each wired to the columns it is made of
// and to those made of it (columns.js). A view of its own rather than a channel
// of the flow's — it draws rows, not cards — which takes the canvas's place
// while it is open. The flow under it is left exactly as it was, selection
// included, so that leaving is a return and not a reload.

// columnsStart is the dataset whose columns open: the one asked for, the one
// selected, or — from a recipe, selected or open in the editor — what it writes.
// The lineage of an output reaches back through the recipe to its inputs, which
// is the table a person reading its code wants beside it.
function columnsStart(dataset) {
  let node = state.nodeById.get(dataset || view.selected?.id);
  if (!dataset && node?.kind !== "dataset" && isEditorOpen()) node = state.editorNode || node;
  if (node?.kind !== "recipe") return node;
  const outputs = (state.flow?.edges || [])
    .filter((e) => e.from === node.id)
    .map((e) => state.nodeById.get(e.to))
    .filter((n) => n?.kind === "dataset");
  if (!outputs.length) {
    toast(tr(`${node.name} writes no dataset of this project: no columns to follow.`, `${node.name} n'écrit aucun dataset de ce projet : pas de colonnes à suivre.`));
    return null;
  }
  // Several outputs are several lineages, and the window opens one at a time:
  // it says which, and a click on another table's header recentres on it.
  if (outputs.length > 1) toast(tr(`${node.name} writes ${outputs.length} datasets: columns of ${outputs[0].name}.`, `${node.name} écrit ${outputs.length} datasets : colonnes de ${outputs[0].name}.`));
  return outputs[0];
}

async function openColumns(dataset) {
  const node = columnsStart(dataset);
  if (node === null) return;
  const id = node?.id;
  if (!node || node.kind !== "dataset") {
    toast(tr("Select a dataset to see its columns.", "Sélectionnez un dataset pour en voir les colonnes."));
    return;
  }
  if (node.foreign) {
    toast(tr(`${node.name} belongs to project ${node.foreign}: its columns are read from that project.`, `${node.name} appartient au projet ${node.foreign} : ses colonnes se lisent depuis ce projet-là.`));
    return;
  }
  const project = state.project;
  const reading = api("/api/column-lineage", {
    instance: state.instance,
    project,
    dataset: id,
    em: String(measureEm()),
  });
  trackLoading("column-lineage", tr(`Columns of ${node.name}`, `Colonnes de ${node.name}`), reading);
  let data;
  try {
    data = await reading;
  } catch (err) {
    toast(err.message);
    return;
  }
  if (state.project !== project) return;
  // Nothing to start from — no declared schema — is an answer, and it is said
  // rather than drawn as a table with no rows.
  if (data.reason && !(data.links || []).length) {
    toast(data.reason);
    return;
  }
  const first = !state.colLineage;
  state.colLineage = { dataset: id, data };
  closeColumnsLost();
  if (first) {
    // The inspector describes the flow object, which is out of sight now; left
    // open it would sit over the columns' right edge. The selection stays, so
    // leaving is still a return to the same dataset.
    closeInspector();
    columns.open(data);
  } else columns.update(data);
  if (data.partial) toast(data.partial);
  renderPill();
}

function leaveColumns() {
  if (!state.colLineage) return;
  state.colLineage = null;
  closeColumnsLost();
  showColCard(null);
  columns.close();
  renderPill();
}

// dropColumns ends the view at once, for a flow that is being replaced under
// it: there is no card left to shrink back into.
function dropColumns() {
  if (!state.colLineage) return;
  state.colLineage = null;
  closeColumnsLost();
  showColCard(null);
  columns.dismiss();
}

// The impasses, as the pill counts them: the recipes that could not be read
// once each, then every column stopped for a reason of its own. A column born
// in its recipe is where it starts, not where the reading failed.
function columnsLost() {
  const data = state.colLineage?.data;
  if (!data) return { stops: [], ends: [], count: 0 };
  const stops = data.stops || [];
  const ends = [];
  for (const b of data.boxes || []) {
    for (const [col, list] of Object.entries(b.ends || {})) {
      for (const e of list) if (!e.origin && !e.stop) ends.push({ table: b.id, col, end: e });
    }
  }
  return { stops, ends, count: stops.length + ends.length };
}

function renderColumnsLost() {
  const { stops, ends, count } = columnsLost();
  colEl.lost.hidden = !state.colLineage || (!count && !state.colLineage.data.partial);
  colEl.lost.textContent = state.colLineage?.data.partial && !count
    ? tr("Lineage cut", "Lineage coupé")
    : `${count} impasse${count > 1 ? "s" : ""}`;
  if (colEl.panel.hidden) return;
  const data = state.colLineage.data;
  let html = "";
  if (data.partial) html += `<div class="cl-lost" role="note"><span class="cl-why">${escapeHTML(data.partial)}</span></div>`;
  for (const s of stops) {
    const n = s.columns;
    html += tr(`<button class="cl-lost" type="button" data-table="${escapeHTML(s.table)}" data-col="${escapeHTML(s.column)}">
      <span class="cl-col"><b>${softBreak(s.recipe)}</b> · ${escapeHTML(s.label || "")} · ${n} column${n > 1 ? "s" : ""}</span>
      <span class="cl-why">${escapeHTML(s.reason || "")}</span></button>`, `<button class="cl-lost" type="button" data-table="${escapeHTML(s.table)}" data-col="${escapeHTML(s.column)}">
      <span class="cl-col"><b>${softBreak(s.recipe)}</b> · ${escapeHTML(s.label || "")} · ${n} colonne${n > 1 ? "s" : ""}</span>
      <span class="cl-why">${escapeHTML(s.reason || "")}</span></button>`);
  }
  for (const { table, col, end } of ends) {
    html += `<button class="cl-lost" type="button" data-table="${escapeHTML(table)}" data-col="${escapeHTML(col)}">
      <span class="cl-col">${softBreak(table)}.<b>${softBreak(colName(col))}</b> · ${escapeHTML(end.recipe || "")}</span>
      <span class="cl-why">${escapeHTML(end.reason)}</span></button>`;
  }
  colEl.body.innerHTML = html;
}

function closeColumnsLost() {
  colEl.panel.hidden = true;
  colEl.lost.setAttribute("aria-expanded", "false");
}

colEl.pill.addEventListener("click", () => openColumns());
colEl.lost.addEventListener("click", () => {
  const open = colEl.panel.hidden;
  colEl.panel.hidden = !open;
  colEl.lost.setAttribute("aria-expanded", String(open));
  renderColumnsLost();
});
colEl.close.addEventListener("click", closeColumnsLost);
colEl.body.addEventListener("click", (e) => {
  const item = e.target.closest(".cl-lost[data-table]");
  if (!item) return;
  columns.centerOn(item.dataset.table, item.dataset.col);
});

columns.on("refocus", (id) => openColumns(id));
columns.on("hover", (info) => showColCard(info));
columns.on("viewport", (scale) => {
  if (state.colLineage) el.zoomLevel.textContent = Math.round(scale * 100) + "%";
});
// Back on the flow, the level is the flow's again.
columns.on("closed", () => {
  el.zoomLevel.textContent = Math.round(view.scale * 100) + "%";
});

// The words a hop is told apart by: copied, renamed, or computed — and for a
// computed one, how.
const DERIVED_WORDS = { agg: tr("aggregated", "agrégée"), window: tr("window", "fenêtre"), case: "CASE", cast: tr("cast", "convertie"), func: tr("computed", "calculée"), expr: tr("computed", "calculée") };

function hopWord(l) {
  if (l.byName) return tr("≈ by name", "≈ par le nom");
  if (l.derived) return DERIVED_WORDS[l.kind] || tr("computed", "calculée");
  return l.fromCol && l.fromCol.toLowerCase() !== (l.toCol || "").toLowerCase() ? tr("renamed", "renommée") : tr("copied", "copiée");
}

// showColCard says, beside a row, where the column comes from and how. Kept
// to the hops into it: what it feeds is on screen already, lit, and a list of
// it here would be a second copy of the picture.
function showColCard(info) {
  const card = colEl.card;
  if (!info || !info.row) {
    card.hidden = true;
    return;
  }
  const { row, ins, outs, ends, source } = info;
  const word = ins.length ? hopWord(ins.find((l) => l.derived) || ins.find((l) => !l.byName) || ins[0]) : "";
  let html = `<div class="cc-head"><span class="cc-name">${softBreak(colName(row.name))}</span>`;
  const kind = ins.some((l) => l.derived) ? "cc-derived" : ins.every((l) => l.byName) ? "cc-byname" : "cc-copied";
  if (word) html += `<span class="cc-kind ${kind}">${word}</span>`;
  html += `</div>`;
  for (const l of ins.slice(0, 4)) {
    html += `<div class="cc-hop"><div class="cc-from">${tr("from", "de")} ${softBreak(l.from)}.<b>${softBreak(colName(l.fromCol))}</b>
      <span class="cc-via">· ${escapeHTML(l.recipe)}${ins.length > 1 ? " · " + hopWord(l) : ""}</span></div>`;
    if (l.expr) html += `<pre class="cc-expr">${escapeHTML(l.expr)}</pre>`;
    if (l.note) html += `<div class="cc-note">${escapeHTML(l.note)}</div>`;
    html += `</div>`;
  }
  if (ins.length > 4) html += tr(`<div class="cc-note">and ${ins.length - 4} other sources</div>`, `<div class="cc-note">et ${ins.length - 4} autres sources</div>`);
  const stops = state.colLineage?.data.stops || [];
  for (const e of ends) {
    // A recipe that could not be read has no box to name it: the card says
    // what kind of recipe it is.
    const label = e.stop ? stops.find((s) => s.recipe === e.recipe)?.label : "";
    const recipe = escapeHTML(e.recipe || "") + (label ? ` (${escapeHTML(label)})` : "");
    html += `<div class="cc-stop${e.origin ? " is-origin" : ""}">${e.side === "up" ? "En amont" : "En aval"}, ${recipe} : ${escapeHTML(e.reason)}</div>`;
  }
  if (source && !ends.some((e) => e.side === "up")) {
    html += tr(`<div class="cc-note">No recipe of the project writes it: it is a source.</div>`, `<div class="cc-note">Aucune recipe du projet ne l'écrit : c'est une source.</div>`);
  }
  const hint = outs ? tr(`Feeds ${outs} column${outs > 1 ? "s" : ""} downstream · `, `Alimente ${outs} colonne${outs > 1 ? "s" : ""} en aval · `) : "";
  html += tr(`<div class="cc-hint">${hint}click to keep the trace lit</div>`, `<div class="cc-hint">${hint}clic pour garder la trace allumée</div>`);
  card.innerHTML = html;
  card.hidden = false;
  const pad = 14;
  const w = card.offsetWidth, h = card.offsetHeight;
  let x = info.x + pad, y = info.y + pad;
  if (x + w > window.innerWidth - 12) x = info.x - w - pad;
  if (y + h > window.innerHeight - 12) y = Math.max(12, window.innerHeight - h - 12);
  card.style.left = `${Math.max(12, x)}px`;
  card.style.top = `${y}px`;
}

// openProjectFlow loads another project and lands on one of its objects. It is
// what a code search result needs: the recipe that matched may live in a
// project this window is not showing.
function openProjectFlow(projectKey, focus) {
  return loadFlow(projectKey).then(() => {
    if (focus && state.nodeById.has(focus)) {
      view.select(focus);
      view.centerOn(focus);
    }
    return state.nodeById.get(focus) || null;
  });
}

// ---- a build, laid out as itself ----
//
// The panel says in what order; this says of what shape. It is the same move as
// isolating a lineage, over a different set: the job's steps and everything the
// flow puts between them, laid out on their own. Nothing new is drawn — the
// canvas is already a DAG renderer, and a build's DAG is the flow cut down to
// the build.
//
// Which is why this is not a diagram in the panel. A build of forty steps in a
// 320px aside is a thumbnail; on the canvas it is the picture, with the zones
// it crosses, the objects it skipped, and every action the flow already has.

async function isolateJob(job) {
  const dag = jobGraph(job);
  if (!dag) {
    toast(tr("This build cannot be laid on the flow shown.", "Ce build ne peut pas être posé sur le flow affiché."));
    return;
  }
  const ids = [...dag.nodes];
  try {
    const flow = await apiPost("/api/subflow", {
      instance: state.instance,
      project: state.project,
      only: ids,
      em: String(measureEm()),
    });
    state.isolated = ids;
    state.jobView = job.id;
    adoptFlow(flow, { morph: true });
    applyJobStates();
    const steps = dag.stages.reduce((n, stage) => n + stage.length, 0);
    toast(tr(`${steps} steps in ${dag.stages.length} stages`, `${steps} étapes en ${dag.stages.length} paliers`));
  } catch (err) {
    toast(err.message);
  }
}

// applyJobStates tells the canvas how far the build has got with each object.
// Called again on every poll, because the point of watching a job on the flow
// is watching it move.
//
// Only the job's targets have a state of their own. The recipes between them
// are not activities — DSS builds datasets, and the recipe is the doing of it —
// so a recipe takes the state of what it writes: running while its output is
// being written, done once it has been. Without that half the DAG would sit
// greyed out behind a front that had already passed it.
function applyJobStates() {
  const job = state.jobs.find((j) => j.id === state.jobView);
  if (!job || job.project !== state.project) {
    view.setJobStates(null);
    return;
  }
  const states = new Map();
  for (const a of job.activities || []) {
    if (a.target && state.nodeById.has(a.target)) states.set(a.target, actState(a));
  }
  for (const id of state.nodeById.keys()) {
    if (states.has(id)) continue;
    const inherited = downstreamState(id, states);
    if (inherited) states.set(id, inherited);
  }
  view.setJobStates(states);
  renderLegend();
}

// downstreamState finds the state of the nearest thing below a node that has
// one. Breadth-first, so an object feeding several steps takes the state of the
// one it reaches first rather than an arbitrary one.
function downstreamState(id, states) {
  const seen = new Set([id]);
  const queue = [id];
  for (let i = 0; i < queue.length; i++) {
    for (const next of state.adj.down.get(queue[i]) || []) {
      if (seen.has(next)) continue;
      if (states.has(next)) return states.get(next);
      seen.add(next);
      queue.push(next);
    }
  }
  return null;
}

// adoptFlow puts a flow on screen without the rest of what opening a project
// does — no overlay, no history, no search reset. Isolating is a change of
// view, not a change of project.
// ---- comparing with another instance ----

initDiff({
  onPainted: () => {
    view.setDiff(diffStates());
    renderLegend();
    renderPill();
  },
  // Clicking a difference goes to the object rather than only naming it: the
  // list says what differs, the flow says where, and the two are worth joining
  // with one click.
  onPick: (ref) => {
    // A scenario is not on the canvas: the difference is read in its panel, the
    // only place where it means something.
    // Opened on its comparison with the instance the list is about: the
    // question asked by clicking a difference is what the difference is.
    if (ref.startsWith("scenario:")) {
      openScenario(ref.slice("scenario:".length), { compareWith: diffAgainst() });
      return;
    }
    const node = state.nodeById.get(ref);
    if (!node) return;
    morph(() => {
      view.select(ref);
      view.centerOn(node);
    });
  },
});

// ---- what changed lately ----

initChanges({
  onPainted: () => {
    view.setDiff(changeStates());
    renderLegend();
    renderPill();
  },
  // What a save changed is read in the object's own panel, in its history.
  onHistory: ({ ref, type, id }) => {
    if (type === "SCENARIO") {
      openScenario(id, { history: true });
      return;
    }
    const node = state.nodeById.get(ref);
    if (!node) return;
    view.select(ref);
    if (node.kind === "recipe") editSelected(node, { history: true });
    else settingsForSelected({ history: true });
  },
  onPick: ({ ref, type, id }) => {
    if (type === "SCENARIO") {
      openScenario(id);
      return;
    }
    const node = state.nodeById.get(ref);
    if (!node) return;
    morph(() => {
      view.select(ref);
      view.centerOn(node);
    });
  },
});

// ---- durations ----
//
// The two painted views — the comparison and the durations — are mutually
// exclusive on purpose. Both take over every card on screen, and a flow trying
// to say "this differs from prod" and "this takes nine minutes" with the same
// colours would say neither.

initTiming({
  onPainted: () => {
    view.setHeat(heatLevels(), zoneHeat());
    renderLegend();
    renderPill();
  },
  onPick: (ref) => {
    const node = state.nodeById.get(ref);
    if (!node) return;
    morph(() => {
      view.select(ref);
      view.centerOn(node);
    });
  },
  // The chain is shown the way a lineage is: it is the same kind of answer, a
  // route through the project, and it already has a control that says what is
  // lit and a key to turn it off.
  onCritical: (chain) => {
    state.lineage = null;
    state.critical = chain;
    state.filter = null;
    state.columnSearch = null;
    // Filled from its first object: the chain is read as the build runs it.
    view.setMatches(new Set(chain), { origins: chain.slice(0, 1) });
    renderPill();
  },
});

// showChanges paints what changed lately and opens the list on it. It takes
// the flow's painted channel from the comparison and the durations: the three
// are statements about every card, and only one can be read at a time.
//
// The button toggles the list, not the painting. The list closes on any press
// elsewhere, and a read that took ten seconds should not be thrown away by the
// press that only meant to bring it back: turning the view off is the list's
// own Effacer, or Escape.
function showChanges({ toggle = false } = {}) {
  if (!state.project) {
    toast(tr("Open a project first.", "Ouvrez un projet d'abord."));
    return;
  }
  if (toggle && isChangesPanelOpen()) {
    closeChangesPanel();
    return;
  }
  if (isChangesOn()) {
    openChangesPanel();
    return;
  }
  clearDiff();
  clearTiming();
  loadChanges();
}

function showTimings({ toggle = false } = {}) {
  if (!state.project) {
    toast(tr("Open a project first.", "Ouvrez un projet d'abord."));
    return;
  }
  if (toggle && isTimingPanelOpen()) {
    closeTimingPanel();
    return;
  }
  if (isTimingOn()) {
    openTimingPanel();
    return;
  }
  clearDiff();
  clearChanges();
  loadTiming();
}

// startCompare hands the painted channel to a comparison with one instance.
function startCompare(instance) {
  clearTiming();
  clearChanges();
  compareWith(instance);
}

// The instances worth comparing against: every other one that has a usable key.
function comparableInstances() {
  return state.instances.filter((i) => i.name !== state.instance && i.hasKey);
}

// The button asks which instance first, and only then has an answer to open
// on. Once a comparison is painted it behaves like its two neighbours: it
// brings the list back rather than asking again.
function openCompareMenu() {
  if (!state.project) {
    toast(tr("Open a project first.", "Ouvrez un projet d'abord."));
    return;
  }
  if (isDiffPanelOpen()) {
    closeDiffPanel();
    return;
  }
  if (isDiffOn()) {
    openDiffPanel();
    return;
  }
  const others = comparableInstances();
  if (!others.length) {
    toast(tr("No other instance configured with a usable key.", "Aucune autre instance configurée avec une clé utilisable."));
    return;
  }
  const items = [{ head: tr("Compare this project with", "Comparer ce projet à") }];
  for (const inst of others) {
    items.push({
      label: inst.name,
      title: inst.url,
      run: () => startCompare(inst.name),
    });
  }
  // The wrapper rather than the button: below 1150 px the button is hidden and
  // pressed from the ⋯ menu, and a hidden element's box is at the origin.
  const box = el.compare.parentElement.getBoundingClientRect();
  openMenu({ items, x: box.left, y: box.bottom + 6, from: el.compare });
}

function adoptFlow(flow, opts) {
  state.flow = flow;
  state.adj = buildAdjacency(flow);
  state.nodeById = new Map((flow.nodes || []).map((n) => [n.id, n]));
  state.lineage = null;
  view.setData(flow, opts);
  renderStats(flow.stats);
  renderLegend();
  renderPill();
}

el.isolate.addEventListener("click", enterIsolation);

// ---- the key ----
//
// The marks on a card are the one thing in this window that cannot be worked
// out by looking at it: a small amber dot is not self-explanatory the way a
// name or an arrow is. So they get a key — and only the ones that can actually
// appear. An instance that reports no build state at all would otherwise be
// given a legend for four marks it never draws, which is worse than none.

const LEGEND = [
  { state: "out_of_date", token: "--warn", label: tr("Out of date", "Périmé") },
  { state: "failed", token: "--danger", label: tr("Build failed", "Build en échec") },
  { state: "empty", token: "--text-faint", label: tr("Never built", "Jamais construit"), hollow: true },
];

// The key for a flow that is one build's DAG. It replaces the ordinary one
// rather than joining it: in that view nothing on the canvas is saying whether
// an object is up to date, so a key for freshness marks would be a key to marks
// that are not drawn. The dots here are the key's own — the flow says the same
// four things with whole cards and the lines between them.
const JOB_LEGEND = [
  { mark: "running", label: tr("Being written", "En cours d'écriture") },
  { mark: "done", label: tr("Built", "Construit") },
  { mark: "failed", label: tr("Failed", "En échec") },
  { mark: "waiting", label: tr("Not built yet", "Pas encore construit") },
];

// The key for a flow painted by a comparison. Like the build's, it replaces the
// ordinary one rather than joining it: in that view the colours are not saying
// whether an object is up to date, and a key to marks that are not drawn is
// worse than none.
// Two states and a silence: an object no recipe produces is a source, and
// painting it would bury the answer under every input the project has.
const COVERAGE_LEGEND = [
  { token: "--ok", label: tr("Built by an active scenario", "Construit par un scénario actif") },
  { token: "--warn", label: tr("Built by none", "Construit par aucun") },
];

const CHANGES_LEGEND = [
  { kind: "created", token: "--ok", label: tr("Created", "Créé") },
  { kind: "changed", token: "--warn", label: tr("Changed", "Modifié") },
];

const DIFF_LEGEND = [
  { status: "only_here", token: "--ok", label: tr("Only here", "Seulement ici") },
  { status: "changed", token: "--warn", label: tr("Different", "Différent") },
  { status: "only_there", token: "--text-faint", label: tr("Only there", "Seulement là-bas"), hollow: true },
];

function renderLegend() {
  if (isCoveragePainted()) {
    el.legend.hidden = false;
    el.legend.innerHTML = COVERAGE_LEGEND
      .map((it) => `<span class="legend-item" style="--mark: var(${it.token})">
        <span class="legend-dot"></span>${escapeHTML(it.label)}</span>`)
      .join("");
    return;
  }
  if (isTimingOn()) {
    el.legend.hidden = false;
    el.legend.innerHTML =
      `<span class="legend-item">${tr("fast", "rapide")}</span>` +
      `<span class="legend-ramp" aria-hidden="true"></span>` +
      `<span class="legend-item">${tr("slow", "lent")}</span>` +
      tr(`<span class="legend-item" style="--mark: var(--accent)"><span class="legend-dot"></span>longest path</span>`, `<span class="legend-item" style="--mark: var(--accent)"><span class="legend-dot"></span>chemin le plus long</span>`);
    return;
  }
  if (isChangesOn()) {
    const present = new Set((changeStates() || new Map()).values());
    const items = CHANGES_LEGEND.filter((it) => present.has(it.kind));
    el.legend.hidden = !items.length;
    el.legend.innerHTML = items
      .map((it) => `<span class="legend-item" style="--mark: var(${it.token})">
        <span class="legend-dot"></span>${escapeHTML(it.label)}</span>`)
      .join("");
    return;
  }
  if (isDiffOn()) {
    const states = diffStates() || new Map();
    const present = new Set(states.values());
    // What only the other instance has is in the key even though nothing on the
    // canvas carries it: it is the one verdict the flow cannot show, and the key
    // is where someone finds out the list holds more than the picture.
    const items = DIFF_LEGEND.filter(
      (it) => present.has(it.status) || it.status === "only_there"
    );
    el.legend.hidden = false;
    el.legend.innerHTML = items
      .map(
        (it) => `<span class="legend-item" data-hollow="${!!it.hollow}" style="--mark: var(${it.token})">
          <span class="legend-dot"></span>${escapeHTML(it.label)}</span>`
      )
      .join("");
    return;
  }
  if (state.jobView) {
    const seen = new Set((state.jobs.find((j) => j.id === state.jobView)?.activities || [])
      .map(actState));
    const steps = JOB_LEGEND.filter((it) => seen.has(it.mark));
    el.legend.hidden = !steps.length;
    el.legend.innerHTML = steps
      .map((it) => {
        const m = JOB_MARKS[it.mark];
        return `<span class="legend-item" data-hollow="${!!m.hollow}" style="--mark: var(${m.token})">
          <span class="legend-dot"></span>${escapeHTML(it.label)}</span>`;
      })
      .join("");
    return;
  }
  const present = new Set((state.flow?.nodes || []).map((n) => n.state).filter(Boolean));
  const items = LEGEND.filter((it) => present.has(it.state));
  // "En construction" is not a state the instance reports — it is one this
  // window knows — so it belongs in the key whenever the key is shown at all.
  if (items.length) items.push({ token: "--accent", label: tr("Building", "En construction") });

  el.legend.hidden = !items.length;
  el.legend.innerHTML = items
    .map(
      (it) => `<span class="legend-item" data-hollow="${!!it.hollow}" style="--mark: var(${it.token})">
        <span class="legend-dot"></span>${escapeHTML(it.label)}</span>`
    )
    .join("");
}

// ---- a build in detail ----
//
// The pill says how far; this says of what. A build with dependencies is a list
// of steps, each writing something that is on screen somewhere, so the panel is
// also a way of moving around the flow: clicking a step goes to what it writes.
//
// It updates under you rather than being a snapshot, because a job that has
// moved on since you opened it is the one thing this panel must not show.

const JOB_MODES = {
  NON_RECURSIVE_FORCED_BUILD: tr("this object alone", "cet objet seul"),
  RECURSIVE_BUILD: tr("what is missing upstream", "ce qui manque en amont"),
  RECURSIVE_FORCED_BUILD: tr("all of upstream", "tout l'amont"),
};

function openJobPanel(jobID) {
  state.openJob = jobID;
  renderJobPanel();
}

function closeJobPanel() {
  state.openJob = null;
  el.jobPanel.hidden = true;
}

function actState(a) {
  if (a.failed) return "failed";
  if (a.done) return "done";
  return a.state === "RUNNING" ? "running" : "waiting";
}

// ---- the shape of a build ----
//
// DSS hands back a job's activities as a map and this client sorts them by id,
// which is alphabetical and therefore says nothing about what ran when. The
// order is not missing, though: it is already on screen. Every activity writes
// an object in the flow, and the flow is precisely the record of what has to be
// written before what. So the execution DAG is not fetched from anywhere — it
// is recovered, by joining the job's targets along the paths the flow already
// draws between them.
//
// The one thing that has to be got right is which objects lie *between* two
// steps. A job builds datasets; the recipes that do the building sit between
// them and are not activities of their own. Leaving them out would drop every
// other node of the DAG, so they are collected on the way through.

function jobGraph(job) {
  // Only answerable against the flow the job ran on: the ids in a job for
  // another project mean nothing here, and guessing would be worse than a list.
  if (!job || job.project !== state.project || !state.flow) return null;
  const acts = job.activities || [];
  if (!acts.length) return null;

  // An activity whose target this flow does not hold cannot be placed. It is
  // kept aside rather than dropped — it ran, and the panel still has to say so.
  const byTarget = new Map();
  const loose = [];
  for (const a of acts) {
    if (a.target && state.nodeById.has(a.target) && !byTarget.has(a.target)) byTarget.set(a.target, a);
    else loose.push(a);
  }
  if (!byTarget.size) return null;
  const steps = new Set(byTarget.keys());

  // Everything the build feeds off, which is the only part of the project that
  // can lie between two of its steps. Without this the forward walk below would
  // tour the whole downstream flow from every target it starts at.
  const upstream = new Set(steps);
  const rising = [...steps];
  while (rising.length) {
    for (const p of state.adj.up.get(rising.pop()) || []) {
      if (upstream.has(p)) continue;
      upstream.add(p);
      rising.push(p);
    }
  }

  // Contract: walk forward from each step until the next steps are reached, and
  // keep what was walked over. A node reached here is in upstream, so it has a
  // path to some step, and it was reached from this one — it is on the way.
  const next = new Map();
  const between = new Set();
  for (const from of steps) {
    const found = new Set();
    const seen = new Set([from]);
    const stack = [from];
    while (stack.length) {
      for (const to of state.adj.down.get(stack.pop()) || []) {
        if (seen.has(to)) continue;
        seen.add(to);
        if (steps.has(to)) { found.add(to); continue; }
        if (!upstream.has(to)) continue;
        between.add(to);
        stack.push(to);
      }
    }
    next.set(from, [...found]);
  }

  // Longest path, so a step waits for the last of the things it depends on
  // rather than the first. Steps sharing a depth are the ones that can run
  // together, which is what makes the grouping worth showing.
  const waiting = new Map([...steps].map((id) => [id, 0]));
  for (const outs of next.values()) for (const to of outs) waiting.set(to, waiting.get(to) + 1);
  const depth = new Map();
  const ready = [...steps].filter((id) => !waiting.get(id));
  for (const id of ready) depth.set(id, 0);
  for (let i = 0; i < ready.length; i++) {
    const id = ready[i];
    for (const to of next.get(id) || []) {
      depth.set(to, Math.max(depth.get(to) ?? 0, depth.get(id) + 1));
      waiting.set(to, waiting.get(to) - 1);
      if (!waiting.get(to)) ready.push(to);
    }
  }
  // A flow is acyclic, but this one was rebuilt from a payload rather than
  // trusted. Anything the sweep could not place goes last instead of vanishing.
  let deepest = 0;
  for (const d of depth.values()) deepest = Math.max(deepest, d);
  for (const id of steps) if (!depth.has(id)) depth.set(id, deepest + 1);

  const stages = [];
  for (const [id, d] of depth) (stages[d] ||= []).push(byTarget.get(id));
  for (const stage of stages) {
    if (stage) stage.sort((a, b) => (a.target || "").localeCompare(b.target || ""));
  }

  return { stages: stages.filter(Boolean), loose, nodes: new Set([...steps, ...between]) };
}

function renderJobPanel() {
  const job = state.jobs.find((j) => j.id === state.openJob);
  if (!job) {
    closeJobPanel();
    return;
  }
  el.jobPanel.hidden = false;
  el.jobTitle.innerHTML = job.targets.map((ref) => softBreak(objectLabel(job, ref))).join(", ");

  const fields = [
    [tr("State", "État"), jobState(job)],
    [tr("Scope", "Portée"), JOB_MODES[job.mode] || job.mode],
    [tr("Started", "Lancé"), since(job.at)],
  ];
  // Shown rather than swallowed: when this window cannot follow a build, the
  // reason is the only thing that leads anywhere.
  if (job.error) fields.push([tr("Tracking", "Suivi"), job.error]);
  if (job.total) fields.push([tr("Steps", "Étapes"), `${job.finished}/${job.total}`]);
  // Named, not just counted. A build writes several objects at once and which
  // ones they are is the question the canvas answers by lighting them — this is
  // the same answer for whoever is reading the panel rather than the flow.
  const now = job.done ? [] : writing(job);
  if (now.length) fields.push([tr("Running", "En cours"), now.map((ref) => objectLabel(job, ref)).join(", ")]);
  el.jobFields.innerHTML = fields
    .map(([k, v]) => `<div><dt>${escapeHTML(k)}</dt><dd>${softBreak(v)}</dd></div>`)
    .join("");

  renderJobFailure(job);

  // Offered once the job has stopped. Relaunching one that is still running
  // would put two builds of the same objects on the instance at once, which is
  // never what "retry" means.
  el.jobRetry.hidden = !job.done;
  el.jobRetry.disabled = false;

  const pct = job.total ? Math.round((job.finished / job.total) * 100) : job.done ? 100 : 0;
  el.jobBarFill.style.width = `${pct}%`;
  el.jobPanel.dataset.state = job.done ? (job.failed ? "failed" : "done") : "running";

  const acts = job.activities || [];
  el.jobActsCount.textContent = acts.length ? String(acts.length) : "";

  // In order when the order can be recovered, in the order DSS sent otherwise.
  // The fallback is not a lesser version of the same thing: a list with no
  // stage headings does not claim an order it cannot vouch for.
  const dag = jobGraph(job);
  el.jobActs.innerHTML = !acts.length
    ? `<li class="jobs-empty">${escapeHTML(job.note || tr("The instance does not detail this job's steps.", "L'instance ne détaille pas les étapes de ce job."))}</li>`
    : dag
      ? dag.stages.map((stage, i) => stageHTML(stage, i, job)).join("") +
        dag.loose.map((a) => actHTML(a, job)).join("")
      : acts.map((a) => actHTML(a, job)).join("");
  // Steps that do not say what they write are followed all the same, but they
  // cannot be lit on the flow — said under the list rather than left to look
  // like a build running over nothing.
  if (acts.length && job.note) {
    el.jobActs.innerHTML += `<li class="jobs-empty">${escapeHTML(job.note)}</li>`;
  }

  // Shown only once there is a DAG to show, and only while the job is on a flow
  // that holds it.
  el.jobIsolate.hidden = !dag;
  el.jobOpen.href = jobURL(job);
}

// renderJobFailure says why a failed job failed, and where that answer came
// from: DSS's own message for the step, or a line of its log picked because it
// reads as an error — which is a reading, and is labelled as one.
function renderJobFailure(job) {
  const f = job.failed ? job.failure : null;
  el.jobFailure.hidden = !job.failed;
  if (!job.failed) return;
  if (!f) {
    // An instance whose poll answered before the server could read anything:
    // still a failure, and still said.
    el.jobFailureStep.textContent = "";
    el.jobFailureMsg.textContent = tr("DSS did not say why this build failed.", "DSS n'a pas dit pourquoi ce build a échoué.");
    el.jobFailureSrc.textContent = "";
    el.jobFailureLog.hidden = true;
    return;
  }
  el.jobFailureStep.textContent = f.target ? `· ${objectLabel(job, flowRef(job, f.target))}` : "";
  el.jobFailureMsg.innerHTML = softBreak(f.message || f.note || tr("DSS did not say why this build failed.", "DSS n'a pas dit pourquoi ce build a échoué."));
  el.jobFailureMsg.classList.toggle("quiet", !f.message);
  el.jobFailureSrc.textContent = f.source === "job"
    ? tr("DSS's message for this step", "Message de DSS pour cette étape")
    : f.source === "log"
    ? tr("Last line of the log that looks like an error", "Dernière ligne du log qui ressemble à une erreur")
    : "";
  el.jobFailureLog.hidden = !(f.log && f.log.length);
  el.jobFailureLog.textContent = (f.log || []).join("\n");
  // The end of a log is what explains it; opened at the top, the box showed
  // the lines leading up to the error and hid the error.
  el.jobFailureLog.scrollTop = el.jobFailureLog.scrollHeight;
}

function stageHTML(stage, i, job) {
  const together = stage.length > 1
    ? tr(`<span class="job-stage-par">${stage.length} in parallel</span>`, `<span class="job-stage-par">${stage.length} en parallèle</span>`)
    : "";
  // The wave being written right now is called out, because "3 in parallel" is
  // a fact about the plan and this is a fact about the moment.
  const live = stage.some((a) => actState(a) === "running");
  return tr(`<li class="job-stage" data-live="${live}"><span>Step ${i + 1}</span>${together}</li>`, `<li class="job-stage" data-live="${live}"><span>Étape ${i + 1}</span>${together}</li>`) +
    stage.map((a) => actHTML(a, job)).join("");
}

// Object ids are names, and names repeat between projects: without the project
// guard a step of one project's build would click through to a lookalike here.
function actHTML(a, job) {
  const name = a.target ? objectLabel(job, a.target) : a.id;
  const known = a.target && job.project === state.project && state.nodeById.has(a.target);
  return `<li class="job-act${known ? "" : " job-act-missing"}" data-state="${actState(a)}"
              data-target="${escapeHTML(a.target || "")}" title="${escapeHTML(a.id)}">
    <span class="job-act-dot"></span>
    <span class="job-act-name">${softBreak(name)}</span>
  </li>`;
}

el.jobClose.addEventListener("click", closeJobPanel);

// retryJob runs the same build again: the same objects, the same scope, on the
// same project — which is the whole point, and why the objects come from what
// was asked for rather than from what the failed job managed to write.
async function retryJob(id) {
  const job = state.jobs.find((j) => j.id === id);
  if (!job) return;
  const objects = job.refs?.length ? job.refs : job.targets;
  if (!objects?.length) {
    toast(tr("This build does not say what it was about: start it again from the object.", "Ce build ne dit pas sur quoi il portait : relancez-le depuis l'objet."));
    return;
  }
  el.jobRetry.disabled = true;
  try {
    const res = await apiPost("/api/build", {
      instance: job.instance,
      project: job.project,
      objects,
      mode: job.mode,
    });
    const again = {
      id: res.jobId,
      instance: job.instance,
      project: job.project,
      mode: job.mode,
      refs: objects,
      targets: res.targets || job.targets,
      state: "RUNNING",
      done: false,
      failed: false,
      at: Date.now(),
    };
    state.jobs.unshift(again);
    renderJobs();
    openJobPanel(again.id);
    toast(tr(`Build started again: ${again.targets.map((ref) => objectLabel(again, ref)).join(", ")}`, `Build relancé : ${again.targets.map((ref) => objectLabel(again, ref)).join(", ")}`));
    watchJob(again);
  } catch (err) {
    el.jobRetry.disabled = false;
    toast(err.message);
  }
}

el.jobRetry.addEventListener("click", () => retryJob(state.openJob));
el.jobIsolate.addEventListener("click", () => {
  const job = state.jobs.find((j) => j.id === state.openJob);
  if (job) isolateJob(job);
});

// A step writes something, and that something is on the canvas.
el.jobActs.addEventListener("click", (e) => {
  const item = e.target.closest(".job-act");
  if (!item || item.classList.contains("job-act-missing")) return;
  morph(() => {
    view.select(item.dataset.target);
    view.centerOn(state.nodeById.get(item.dataset.target), Math.max(view.scale, 0.6));
  });
});

closeOnOutside({
  isOpen: () => !el.jobsPanel.hidden,
  inside: ".jobs-wrap",
  close: () => setJobsPanel(false),
});

// ---- context menu ----
//
// Every action here already exists in the inspector. The menu is about reaching
// them where the object is, rather than across the window — which on a flow you
// are reading left to right is most of the distance there is.
//
// One thing is deliberately absent: the build that rebuilds everything upstream
// whether it needs it or not. It is the only action in this window that can run
// for hours, and in the inspector it arms before it runs. There is nowhere to
// arm in a menu, and an hour of cluster time should not be one click from a
// right-click.

// The button the menu hangs from, when it hangs from one: it opens out of it and
// folds back into it. A menu at a point on the canvas has no such button.
// menuGen tells a fold that was asked for from one opened since — the fold runs
// a frame late, and must not close the menu that replaced it.
let menuFrom = null;
let menuGen = 0;

function closeMenu(animate = true) {
  const gen = ++menuGen;
  const origin = menuFrom;
  const from = animate ? origin : null;
  menuFrom = null;
  const hide = () => {
    // Whatever supersedes this fold, the island it came from is not hidden by it.
    origin?.classList.remove("pop-open");
    if (origin) origin.style.minWidth = "";
    if (gen !== menuGen) return;
    el.menu.hidden = true;
    el.menu.innerHTML = "";
  };
  if (from) morphPop(from, el.menu, false, hide);
  else hide();
  view.release();
}

function isMenuOpen() {
  return !el.menu.hidden;
}

function menuItems({ node, zone }) {
  // On a card of the selection, the menu is about the selection: the one
  // right-clicked is how it was reached, not what it is about.
  if (node && isMultiOpen() && multiIds().includes(node.id)) {
    const n = multiIds().length;
    const datasets = multiIds().filter((id) => {
      const m = state.nodeById.get(id);
      return m && m.kind === "dataset" && !m.foreign;
    }).length;
    return [
      { head: tr(`${n} objects selected`, `${n} objets sélectionnés`) },
      // Reading all of them at once: the recipe a selection of tables asks for
      // is the one that joins or stacks them.
      ...(datasets
        ? [{ label: datasets > 1 ? tr(`New recipe on these ${datasets} datasets`, `Nouvelle recipe sur ces ${datasets} datasets`) : tr("New recipe on this dataset", "Nouvelle recipe sur ce dataset"), hint: "N", run: () => compose("recipe") }]
        : []),
      { label: tr("Build what is missing…", "Construire ce qui manque…"), hint: "⇧B", run: () => buildMulti("RECURSIVE_BUILD") },
      { label: tr("Change zone…", "Changer de zone…"), run: () => focusMultiZone() },
      { label: tr("Clear the selection", "Vider la sélection"), hint: tr("Esc", "Échap"), run: () => setSelection([]) },
      { sep: true },
      { label: tr(`Delete the ${n}…`, `Supprimer les ${n}…`), hint: tr("Del", "Suppr"), danger: true, run: () => deleteMulti() },
    ];
  }
  if (node) {
    const [canBuild, why] = buildability(node);
    // The right-click selects nothing, so an entry that acts on the selection
    // selects its card first — only then, and only for those: copying a name
    // should not open the inspector any more than the right-click should.
    const on = (fn) => () => {
      if (view.selected?.id !== node.id) view.select(node.id);
      fn();
    };
    return [
      { head: node.name },
      { label: tr("Frame the lineage", "Cadrer le lineage"), hint: "L", run: on(() => showLineage()) },
      {
        label: tr("Isolate the lineage", "Isoler le lineage"),
        hint: "I",
        run: on(() => {
          showLineage();
          enterIsolation();
        }),
      },
      ...(node.kind === "dataset" && !node.foreign
        ? [{ label: tr("Column lineage", "Lineage des colonnes"), hint: "⇧L", run: on(() => openColumns(node.id)) }]
        : []),
      { sep: true },
      {
        label: tr("Build this object", "Construire cet objet"),
        hint: "B",
        disabled: !canBuild,
        title: why,
        run: on(() => runBuild("NON_RECURSIVE_FORCED_BUILD", node)),
      },
      {
        label: tr("Build what is missing", "Construire ce qui manque"),
        hint: "⇧B",
        disabled: !canBuild,
        title: why,
        run: on(() => runBuild("RECURSIVE_BUILD", node)),
      },
      // The widest one is in the menu too, and it still arms rather than
      // running: the ellipsis says a confirmation follows, and the confirming
      // press lands on the panel's button, where what is about to happen is
      // written out. A menu entry that started hours of compute on one click,
      // right under the two cheap ones, would be the easiest mistake here.
      {
        label: tr("Rebuild all upstream…", "Tout reconstruire en amont…"),
        hint: "⌥B",
        disabled: !canBuild,
        title: why,
        run: on(() => forcedBuildSelected()),
      },
      { sep: true },
      // What only makes sense for this kind of object is left out on the
      // others rather than greyed: a recipe's menu with three dataset entries
      // in it reads as three things the recipe cannot do yet. The palette
      // already offers per kind, and the two should agree.
      ...(node.kind === "recipe"
        ? [
            { label: tr("Edit the code", "Éditer le code"), hint: "E", run: on(() => editSelected()) },
            // Not `on`: it reads the recipe and selects nothing, so that the
            // editor open on another one stays where it is.
            { label: tr("Open beside", "Ouvrir à côté"), hint: "⇧E", run: () => openBeside(node) },
            { label: tr("Recipe settings", "Réglages de la recipe"), hint: "S", run: on(() => settingsForSelected()) },
          ]
        : []),
      ...(node.kind === "dataset" && !node.foreign
        ? [
            { label: tr("Dataset settings", "Réglages du dataset"), hint: "S", run: on(() => settingsForSelected()) },
            { label: tr("First rows", "Premières lignes"), hint: "D", run: on(() => settingsForSelected({ data: true })) },
            // Only for a table the console can name: one entry, and the reason
            // it cannot, if there is one, is said by the console itself.
            ...(node.subType === "Snowflake"
              ? [{ label: tr("Query…", "Interroger…"), hint: "⇧Q", run: () => queryTable(node.name) }]
              : []),
            // Creating, from the object it would read.
            { label: tr("New recipe from here", "Nouvelle recipe à partir d'ici"), hint: "N", run: on(() => compose("recipe")) },
          ]
        : []),
      // One entry, not a list. The zones of a real project are a dozen lines,
      // and a right-click that answers with a dozen lines is a right-click you
      // have to read — while the thing it was opened for is two entries above.
      // So the menu points at the control instead of reproducing it. An object
      // of another project is not in this flow's zones to move.
      ...(node.foreign || (node.kind !== "recipe" && node.kind !== "dataset")
        ? []
        : [{ label: tr("Rename…", "Renommer…"), hint: "F2", run: on(() => renameSelected()) }]),
      ...(node.foreign ? [] : [{ label: tr("Change zone…", "Changer de zone…"), run: on(() => focusZone()) }]),
      // One entry, not a list: when several scenarios build the object, it
      // opens the first and the panel shows the others.
      ...(scenariosBuilding(node.id).length
        ? [{
            label: tr(`See scenario ${scenariosBuilding(node.id)[0]}`, `Voir le scénario ${scenariosBuilding(node.id)[0]}`),
            run: () => openScenario(scenariosBuilding(node.id)[0]),
          }]
        : []),
      // Last, and on its own: the one entry here that destroys something should
      // not sit between two it could be mistaken for. It opens the panel rather
      // than deleting — there is nowhere to arm in a menu. Another project's
      // object is not this project's to delete.
      ...(node.foreign
        ? []
        : [
            { sep: true },
            { label: tr("Delete…", "Supprimer…"), hint: tr("Del", "Suppr"), danger: true, run: on(() => deleteSelected()) },
          ]),
    ];
  }
  if (zone) {
    const editable = (state.flow?.zones || []).some((z) => z.id === zone.id);
    const items = [
      { head: zone.name || tr("Default zone", "Zone par défaut") },
      { label: tr("Edit the zone…", "Modifier la zone…"), disabled: !editable, run: () => editZone(zone) },
      { label: tr("Select its objects", "Sélectionner ses objets"), run: () => setSelection(zoneMembers(zone.id).map((n) => n.id)) },
      { label: tr("Open the zone", "Ouvrir la zone"), run: () => view.openZone(zone) },
      { label: tr("See the whole project", "Voir tout le projet"), hint: "F", run: () => view.fit() },
    ];
    // Pressed on the empty part of a zone in the flow, the menu keeps what it
    // offers on the empty canvas: on a zoned project that is nearly all of it.
    if (!view.zoneMode) {
      items.push({ sep: true },
        { label: tr("New recipe", "Nouvelle recipe"), hint: "N", run: () => compose("recipe") },
        { label: tr("New dataset", "Nouveau dataset"), hint: "⇧N", run: () => compose("dataset") });
    }
    return items;
  }
  return [
    { label: tr("New recipe", "Nouvelle recipe"), hint: "N", run: () => compose("recipe") },
    { label: tr("New dataset", "Nouveau dataset"), hint: "⇧N", run: () => compose("dataset") },
    { sep: true },
    { label: tr("Fit the view", "Ajuster la vue"), hint: "F", run: () => view.fit() },
    { label: tr("Refresh the flow", "Rafraîchir le flow"), hint: "R", run: () => state.project && loadFlow(state.project, { refresh: true }) },
    { label: tr("Project variables", "Variables du projet"), hint: "V", run: () => openProjectVariables() },
    { label: tr("Project documentation", "Documentation du projet"), hint: "", run: () => openProjectDocs() },
  ];
}

function openMenu(target) {
  // A caller may bring its own entries. The menu is a way of putting a short
  // list of actions at a point on the screen; what those actions are is not
  // always a question about an object.
  const items = target.items || menuItems(target);
  el.menu.innerHTML = items
    .map((it, i) => {
      if (it.sep) return `<div class="menu-sep"></div>`;
      if (it.head) return `<div class="menu-head">${escapeHTML(it.head)}</div>`;
      const hint = it.hint ? `<kbd class="kbd-hint">${escapeHTML(it.hint)}</kbd>` : "";
      return `<button class="menu-item${it.danger ? " menu-item-danger" : ""}" type="button" role="menuitem" data-i="${i}"
        ${it.disabled ? "disabled" : ""} title="${escapeHTML(it.title || "")}">
        <span>${escapeHTML(it.label)}</span>${hint}</button>`;
    })
    .join("");

  // Placed at the pointer, then pulled back inside the window: a menu that
  // opens half off the screen is worse than one that opens slightly beside
  // where you clicked.
  const gen = ++menuGen;
  menuFrom = target.from ? islandOf(target.from) : null;
  const show = () => {
    if (gen !== menuGen) return;
    // A menu from a button takes the place of its island and is at least as
    // wide; one at a point on the canvas goes where it was asked.
    el.menu.style.minWidth = "";
    el.menu.hidden = false;
    el.menu.style.left = "0px";
    el.menu.style.top = "0px";
    let box = el.menu.getBoundingClientRect();
    let place = target;
    if (menuFrom) {
      // The island grows to the menu's width, so that nothing beside it is
      // covered: the menu is what the island has become, not a lid over it.
      menuFrom.style.minWidth = `${Math.ceil(box.width)}px`;
      place = menuFrom.getBoundingClientRect();
      el.menu.style.minWidth = `${Math.max(Math.ceil(box.width), place.width)}px`;
      box = el.menu.getBoundingClientRect();
      place = { x: place.left, y: place.top };
    }
    const x = Math.min(place.x, window.innerWidth - box.width - 8);
    const y = Math.min(place.y, window.innerHeight - box.height - 8);
    el.menu.style.left = `${Math.max(8, x)}px`;
    el.menu.style.top = `${Math.max(8, y)}px`;
  };
  if (menuFrom) morphPop(menuFrom, el.menu, true, show);
  else show();

  el.menu.onclick = (e) => {
    const btn = e.target.closest(".menu-item");
    if (!btn || btn.disabled) return;
    closeMenu(false);
    morph(() => items[Number(btn.dataset.i)].run());
  };
}

view.on("menu", openMenu);

// Anything that moves the world under the menu closes it: it is anchored to a
// point on the screen, and that point stops meaning what it meant. Losing focus
// is not one of those things — and listening for it closes the menu before it
// has been seen, since a right click takes focus on its way in.
//
// A press inside the menu is spared, and that exemption is the whole of the
// thing working. The listener captures, so it runs before the click it is about
// to make impossible: closing tears the buttons out of the document, and the
// click then lands on nothing. The menu would shut with nothing having happened.
for (const event of ["wheel", "resize"]) {
  window.addEventListener(event, () => { if (isMenuOpen()) closeMenu(); }, true);
}
window.addEventListener("pointerdown", (e) => {
  if (isMenuOpen() && !(e.target instanceof Element && e.target.closest("#menu"))) closeMenu();
}, true);

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast(tr(`Copied: ${text}`, `Copié : ${text}`));
  } catch {
    toast(tr("Copying is impossible in this browser.", "Copie impossible dans ce navigateur."));
  }
}

// ---- inspector ----

view.on("select", (node) => {
  if (isZonePanelOpen()) {
    closeZonePanel();
    view.setZoneSelection([]);
  }
  // A click on one card, or on nothing, is a selection of one or none: the
  // selection of several ends there, as it does in any editor.
  if (isMultiOpen()) {
    hideMulti();
    view.setMulti([]);
  }
  // The storage panel is about that set, and goes with it.
  if (isStorageOpen()) closeStoragePanel();
  if (!node) { closeInspector(); return; }

  // The inspector may be showing a scenario: give it back its other content
  // before filling it, otherwise the object's fields would be written under a
  // list of steps left on screen.
  closeScenario();
  // A panel holding the seat keeps it: the selection is read into the inspector
  // all the same, for the moment the panel gives the seat back.
  el.inspector.hidden = isEditorOpen() || isDatasetPanelOpen() || isVariablesOpen() || isDocsOpen();
  el.inspRun.hidden = true;
  el.inspKind.textContent = node.kind.replace(/_/g, " ");
  el.inspKind.style.setProperty("--badge-color", nodeColor(node.kind));
  // innerHTML rather than textContent: the name carries its break points.
  el.inspName.innerHTML = softBreak(node.name);
  inspRename.refresh();

  renderInspectorFields(node);

  el.inspOpen.href = dssURL(node);
  el.inspEdit.hidden = node.kind !== "recipe";
  el.inspSettings.hidden = node.kind !== "dataset" || !!node.foreign;
  el.inspDelete.hidden = !!node.foreign;
  renderZoneBox(node);
  renderInputsBox(node);
  renderBuild(node);
  renderColumnList(node);

  // The lineage comes with the selection. It does not reframe the view and says
  // nothing in the toast: you clicked something you could see, and you should
  // still be looking at it — both of those belong to the explicit ask, not to
  // every click.
  if (state.jobView) {
    clearLineage();
  } else {
    state.critical = null;
    state.lineage = { id: node.id };
    state.filter = null;
    state.columnSearch = null;
    state.scenarioLit = null;
    view.setMatches(walkLineage(node.id), { origins: [node.id] });
  }
  // Unconditionally: with no lineage lit (a build is on the flow), clearLineage
  // has nothing to do and returns early, and the pill still has to hear that
  // something is selected — isolating walks a lineage on demand.
  renderPill();
});

// ---- les champs de l'inspecteur ----

// What is read about an object, and not what is seen on the canvas.
//
// There used to be « Level », « Upstream » and « Downstream »: three facts about
// the object's *place* in the layout, which a glance at the flow already gives,
// and which took the room of what cannot be seen — where the table really is,
// whether DSS owns its data, what it is for.
//
// Rendered once, from what is already in hand: the definition comes with the
// flow, and the metrics and build history are read for the whole project right
// after it (see loadDetails). The panel used to read them on each selection and
// grow its last lines a moment after opening, on every new object.
function renderInspectorFields(node) {
  const fields = [];
  // The id is repeated only when it says something other than the title — for an
  // object of another project, it carries the project key in front. On an object
  // from here both are the same word, and the line only stole two lines of height
  // from a thirty-five-character name.
  if (node.id !== node.name) fields.push([tr("Id", "Identifiant"), node.id]);
  if (node.subType) fields.push(["Type", node.subType]);
  if (node.foreign) fields.push([tr("Project", "Projet"), node.foreign]);

  for (const row of datasetFields(node)) fields.push(row);

  const read = detailsOf(node.id);
  const timing = read?.timing || null;
  const metrics = read?.metrics || null;
  if (node.state) {
    fields.push([tr("State", "État"), STATE_WORDS[node.state] || node.state]);
  } else if (node.kind !== "recipe" && state.flow && !state.flowHasStates) {
    // Said, rather than left absent. A line that vanishes reads « nothing to
    // report », and that is not what happens: on the probed instance, the flow
    // graph carries no state and the three endpoints that could return it answer
    // 404. It is a fact about the instance, not about the object.
    fields.push([tr("State", "État"), tr("not returned by this instance", "non rendu par cette instance"), "note"]);
  }
  // The date *and* the time elapsed. « 3 h ago » reads at once and compares to
  // nothing; « 28/09 14:02 » compares to the hour of the scenario that should
  // have built it. Both fit on one line.
  //
  // Three sources for the same question, in the order they deserve to be
  // believed: the metric DSS computed on that very object, then what the flow
  // carries, then the last job that wrote it. The first is the only one covering
  // the whole project — the history stops at the last twenty builds, which on a
  // real project is thirty-two objects out of five hundred and sixty-six.
  const builtAt = (metrics && metrics.builtAt) || node.lastBuilt || (timing && timing.lastAt);
  if (builtAt) {
    const outcome = metrics && metrics.built === "failed" ? tr(" · failed", " · en échec")
      : metrics && metrics.built === "ok" ? tr(" · succeeded", " · réussi") : "";
    fields.push([tr("Last build", "Dernier build"), `${stamp(builtAt)} · ${since(builtAt)}${outcome}`]);
  }
  // One source per line, never two. The metric says the duration of this
  // object's last build; the history says that of the project's last twenty
  // builds, average included. Gluing one's average to the other's last value
  // would make a line that contradicts itself as soon as they diverge.
  if (metrics && metrics.buildMs) {
    fields.push([tr("Duration", "Durée"), humanMS(metrics.buildMs)]);
  } else if (timing && timing.lastMs) {
    const mean = timing.runs > 1
      ? tr(` · avg. ${humanMS(timing.meanMs)} over ${timing.runs} builds`, ` · moy. ${humanMS(timing.meanMs)} sur ${timing.runs} builds`) : "";
    fields.push([tr("Duration", "Durée"), humanMS(timing.lastMs) + mean]);
  }
  if (metrics && metrics.recordsPresent) {
    fields.push([tr("Rows", "Lignes"), metrics.records.toLocaleString("fr-FR")]);
  }
  if (metrics && metrics.warningsPresent && metrics.warnings > 0) {
    fields.push([tr("Warnings", "Avertissements"), String(metrics.warnings), "note"]);
  }
  // Only in the seconds after a project opens, before the project-wide
  // reading has landed — or for good when it failed. Said, rather than lines
  // that are simply missing and would read as "never built".
  if (!state.details && state.detailsOne.get(node.id) === undefined && (node.kind === "dataset" || node.kind === "recipe")) {
    fields.push([tr("Metrics", "Mesures"), state.detailsError
      ? `illisibles : ${state.detailsError}` : tr("reading…", "lecture en cours…"), "note"]);
    if (!state.detailsError) askDetails(node.id);
  }
  // Who builds this. The question one asks looking at a table, and a line absent
  // when the answer is « nobody » would be a blank read as « not loaded yet » —
  // so it only shows once the scenarios have been read.
  if (scenariosLoaded()) {
    const by = scenariosBuilding(node.id);
    if (by.length) fields.push([tr("Built by", "Construit par"), by.join(", ")]);
  }

  el.inspFields.innerHTML = fields
    .map(([k, v, kind]) => kind === "prose" || kind === "note"
      ? `<div><dt>${escapeHTML(k)}</dt><dd class="${kind}">${escapeHTML(v)}</dd></div>`
      : `<div><dt>${escapeHTML(k)}</dt><dd>${softBreak(v)}</dd></div>`)
    .join("");
}

// stamp is a short date: the day and the hour, the year only when it is not
// this one. A build happens within the day or the week, and the year spelt out
// on every line would say nothing more.
function stamp(ms) {
  const d = new Date(ms);
  const dm = `${String(d.getDate()).padStart(2, "0")}/${String(d.getMonth() + 1).padStart(2, "0")}`;
  const year = d.getFullYear() === new Date().getFullYear() ? "" : `/${String(d.getFullYear()).slice(2)}`;
  return `${dm}${year} ${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

// datasetFields is what the definition says of a dataset, **in short**: the
// connection, and where the table is on it. The rest — the labels, the storage
// details, whether DSS owns the data — is in the settings panel, which is made
// for that; the inspector answers « what is it, and where », not everything.
//
// Nothing is invented: each line comes from a field the instance returned, and
// an unreadable definition says so instead of leaving a blank that would read
// as « nothing to report ».
function datasetFields(node) {
  if (node.kind !== "dataset") return [];
  const read = detailsOf(node.id);
  if (read?.unread) return [[tr("Definition", "Définition"), read.unread, "note"]];
  // Worked out in Go, from the listing read with the flow — or, for an object
  // of another project, with the rest of the details.
  const lines = node.details || read?.details || [];
  return lines.map((d) => [d.label, d.value, d.kind]);
}

// loadDetails reads what the inspector shows beyond the flow, for the whole
// project, right after the flow. The server started the same reading when it
// fetched the flow, so this mostly waits for one already under way. A panel
// open on a selection when it lands is filled in; one opened after never has
// to be.
async function loadDetails(projectKey, seq) {
  state.details = null;
  state.detailsError = null;
  state.detailsOne = new Map();
  try {
    const res = await api("/api/flow/details", { instance: state.instance, project: projectKey });
    if (seq !== state.requestSeq) return;
    state.details = new Map(Object.entries(res.nodes || {}));
  } catch (err) {
    if (seq !== state.requestSeq) return;
    state.detailsError = err.message;
  }
  if (view.selected && !el.inspector.hidden) renderInspectorFields(view.selected);
}

// detailsOf is what has been read about one object: from the whole project's
// reading once it has landed, from a reading of that object alone before.
function detailsOf(id) {
  return state.details?.get(id) || state.detailsOne.get(id);
}

// askDetails reads one object's details ahead of the project's reading, for
// the inspector open on it. The server answers from what it already has, or
// reads that one dataset in front of the rest. A failure is left to the
// project's reading, which says it in the panel.
function askDetails(id) {
  if (!state.project || state.detailsOne.has(id)) return;
  const seq = state.requestSeq;
  const asked = state.detailsOne;
  asked.set(id, undefined);
  api("/api/flow/details", { instance: state.instance, project: state.project, object: id })
    .then((res) => {
      if (seq !== state.requestSeq || asked !== state.detailsOne) return;
      asked.set(id, res.nodes?.[id] || {});
      if (view.selected?.id === id && !el.inspector.hidden) renderInspectorFields(view.selected);
    }, () => {
      if (asked === state.detailsOne) asked.delete(id);
    });
}

// preloadScenarios reads the project's scenarios right after the flow, so that
// `*nom` in the palette answers at the first letter instead of starting a
// reading of every definition then. Not a refresh: a flow reloaded after a
// build or a save keeps the scenarios it already has, since none of those
// changes a scenario. What lands is what the inspector's « Construit par »
// line waits for, and a failure is kept where the palette would say it.
function preloadScenarios(seq) {
  if (scenariosLoaded()) return;
  const reading = loadScenarios();
  trackLoading("scenarios", tr("Scenarios", "Scénarios"), reading);
  reading.then(() => {
    if (seq !== state.requestSeq) return;
    if (view.selected && !el.inspector.hidden) renderInspectorFields(view.selected);
    refreshPalette();
  }, (err) => {
    if (seq !== state.requestSeq) return;
    state.scenariosError = tr(`Unreadable scenarios: ${err.message}`, `Scénarios illisibles : ${err.message}`);
    refreshPalette();
  });
}

// humanMS says a duration the way the panel and the server do.
function humanMS(ms) {
  if (!ms || ms <= 0) return "—";
  if (ms < 1000) return `${ms} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  if (ms < 3_600_000) {
    return `${Math.floor(ms / 60_000)} min ${String(Math.floor((ms % 60_000) / 1000)).padStart(2, "0")} s`;
  }
  return `${Math.floor(ms / 3_600_000)} h ${String(Math.floor((ms % 3_600_000) / 60_000)).padStart(2, "0")} min`;
}

function closeInspector() {
  closeScenario();
  closeZonePanel();
  view.setZoneSelection([]);
  if (isMultiOpen()) {
    hideMulti();
    view.setMulti([]);
  }
  el.inspector.hidden = true;
  el.inspRun.hidden = true;
  dropObjectChrome();
  el.zoneBox.hidden = true;
  el.build.hidden = true;
  el.columns.hidden = true;
  clearLineage();
}

// dropObjectChrome hides what the inspector shows for flow objects outside the
// body a scenario swaps out: the action buttons sit in the shared footer, and
// the zone and multi-selection panels are siblings of that body, not inside it.
// Left alone, a scenario opened over a selected recipe kept its « Edit the
// code » and « Delete » under the steps.
function dropObjectChrome() {
  el.inspEdit.hidden = true;
  el.inspSettings.hidden = true;
  el.inspDelete.hidden = true;
  if (isZonePanelOpen()) {
    closeZonePanel();
    view.setZoneSelection([]);
  }
  if (isMultiOpen()) {
    hideMulti();
    view.setMulti([]);
  }
}

// Deep links into DSS. An object of another project lives there, so the link has
// to follow it rather than 404 in the current one.
function dssURL(node) {
  const inst = state.instances.find((i) => i.name === state.instance);
  if (!inst) return "#";
  const { project, name } = addressOf(node, state.project);
  const base = inst.url.replace(/\/$/, "");
  const encoded = encodeURIComponent(name);
  switch (node.kind) {
    case "recipe":
      return `${base}/projects/${project}/recipes/${encoded}/`;
    case "managed_folder":
      return `${base}/projects/${project}/managedfolder/${encoded}/`;
    case "saved_model":
      return `${base}/projects/${project}/savedmodels/${encoded}/`;
    default:
      return `${base}/projects/${project}/datasets/${encoded}/explore/`;
  }
}

function nodeColor(kind) {
  const map = {
    dataset: "--node-dataset",
    recipe: "--node-recipe",
    managed_folder: "--node-folder",
    saved_model: "--node-model",
    model_evaluation_store: "--node-model",
    streaming_endpoint: "--node-streaming",
  };
  return getComputedStyle(document.documentElement)
    .getPropertyValue(map[kind] || "--node-unknown").trim();
}

// ---- the scenarios ----

// openScenario puts the scenario in the inspector, in place of the body that
// describes a flow object. Same aside, same chrome, two contents: a scenario is
// read while looking at the flow, not in a panel covering it.
function openScenario(id, options = {}) {
  morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeComposer();
    closeRemovePanel();
    closeStoragePanel();
    dropObjectChrome();
    openScenarioId(id, options);
  });
}

// lightScenario puts on the flow what a scenario builds, through the same
// channel as a lineage: it is the same kind of answer, a set of objects, and
// the pill must be able to say which of the two is lit.
function lightScenario(what) {
  const hits = new Set();
  for (const ref of what.refs || []) {
    if (state.nodeById.has(ref)) hits.add(ref);
  }
  state.lineage = null;
  state.critical = null;
  state.columnSearch = null;
  state.filter = null;
  state.scenarioLit = { ...what, count: hits.size, missing: (what.refs || []).length - hits.size };
  view.setMatches(hits);
  view.zoomToMatches();
  renderPill();
  if (state.scenarioLit.missing) {
    // A scenario can build another project's object, and the flow on screen does
    // not have it. A count that shrinks without saying so would read as « it
    // builds fewer ».
    toast(tr(`${hits.size} lit here of ${(what.refs || []).length}: the rest is in other projects.`, `${hits.size} allumés ici sur ${(what.refs || []).length} : le reste est dans d'autres projets.`));
  }
}

function paintCoverage(coverage) {
  if (!coverage) {
    view.setCoverage(null);
    renderLegend();
    return;
  }
  const states = new Map();
  for (const ref of Object.keys(coverage.byObject || {})) states.set(ref, "covered");
  for (const ref of coverage.orphans || []) states.set(ref, "orphan");
  view.setCoverage(states);
  renderLegend();
}

// scenariosBuilding answers the question asked while looking at a table: what
// builds this. Read off the coverage the list already fetched — asking again
// per selection would be one request per click for an answer that does not move.
function scenariosBuilding(ref) {
  return scenariosLoaded()?.coverage?.byObject?.[ref] || [];
}

// ---- the palette ----
//
// Everything here is reachable from a shortcut, which is the problem: a shortcut
// is only reachable by someone who knows it exists. This is the other door, and
// it teaches the shortcuts rather than replacing them — every entry carries its
// own. It is also the only search: the objects of the flow, their columns, the
// projects of the instance and the commands all come out of the same field.
//
// The entries are rebuilt on every keystroke rather than kept, because half of
// them depend on what is selected and a palette offering to build an object that
// is no longer selected would be worse than one that offers less.

initPalette({ source: paletteEntries });

// The framing a search lands on and the C key repeats: the object centred and
// at least at reading size, so that a card found from afar is legible on arrival
// rather than a dot in the middle of the screen.
function focusNode(node) {
  if (node) view.centerOn(node, Math.max(view.scale, 1));
}

function paletteEntries({ kind, q }) {
  // Columns are read right after the flow (preloadColumns); this covers the
  // moment before they land, and a reading that failed. It is told to wait
  // rather than shown nothing, and re-read when the index lands.
  if (kind === "column") {
    if (!state.project) return { notice: tr("Open a project to search for a column.", "Ouvrez un projet pour chercher une colonne.") };
    if (!state.columns || state.columnsFor !== columnsKey(state.project)) {
      ensureColumns().then(refreshPalette, (err) => toast(err.message, true));
      return { notice: tr("Reading the schemas…", "Lecture des schémas…") };
    }
  }

  // Scenarios are read right after the flow (preloadScenarios); this only
  // covers the seconds before that reading lands, and a project whose reading
  // was lost. Without the sigil they are searched as soon as they are there.
  if (kind === "scenario") {
    if (!state.project) return { notice: tr("Open a project to search for a scenario.", "Ouvrez un projet pour chercher un scénario.") };
    if (!scenariosLoaded()) {
      // A reading that failed is said, not retried at every keystroke: the same
      // endpoint would answer the same error as many times as one types.
      if (state.scenariosError) return { notice: state.scenariosError };
      loadScenarios().then(refreshPalette, (err) => {
        state.scenariosError = tr(`Unreadable scenarios: ${err.message}`, `Scénarios illisibles : ${err.message}`);
        refreshPalette();
      });
      return { notice: tr("Reading the scenarios…", "Lecture des scénarios…") };
    }
    // « None matches » and « there are none » are not the same answer, and only
    // the second is worth stopping the search for. The unreadable ones count: they
    // exist, and they are in the list below.
    const loaded = scenariosLoaded();
    if (!loaded.scenarios?.length && !loaded.lost?.length) {
      return { notice: tr("This project has no scenario: nothing runs there on its own.", "Ce projet n'a aucun scénario : rien n'y tourne tout seul.") };
    }
  }

  // The code search is asked of the server, not of what is already loaded, and
  // a one-letter query would ask it of every recipe of the instance for an
  // answer nobody wants.
  if (kind === "code") {
    if (q.length < 2) return { notice: tr("Type at least two characters to search for in the code.", "Tapez au moins deux caractères à chercher dans le code.") };
    runCodeSearch(q);
    const notice = codeNotice(state.codeSearch);
    if (notice) return { notice };
  }

  const node = view.selected;
  const out = [];
  const add = (label, hint, run, sub = "") =>
    out.push({ kind: "command", label, hint, run, sub, weight: 1.15 });

  // The same for a selection of several, which is then what "selected" means.
  if (isMultiOpen()) {
    const sub = tr(`${multiIds().length} objects selected`, `${multiIds().length} objets sélectionnés`);
    add(tr("Build what is missing…", "Construire ce qui manque…"), "⇧B", () => buildMulti("RECURSIVE_BUILD"), sub);
    add(tr("Change zone…", "Changer de zone…"), "", () => focusMultiZone(), sub);
    add(tr("Delete the selection…", "Supprimer la sélection…"), tr("Del", "Suppr"), () => deleteMulti(), sub);
    add(tr("Clear the selection", "Vider la sélection"), tr("Esc", "Échap"), () => setSelection([]), sub);
  }

  // What can be done to the selected object comes first and says which object it
  // means: the palette is opened mid-thought, and "Construire cet objet" with no
  // object named is a question rather than an answer.
  if (node) {
    const [canBuild] = buildability(node);
    if (canBuild) {
      add(tr("Build this object", "Construire cet objet"), "B", () => runBuild("NON_RECURSIVE_FORCED_BUILD", node), node.name);
      add(tr("Build what is missing", "Construire ce qui manque"), "⇧B", () => runBuild("RECURSIVE_BUILD", node), node.name);
      add(tr("Rebuild all upstream…", "Tout reconstruire en amont…"), "⌥B", () => forcedBuildSelected(), node.name);
    }
    if (node.kind === "recipe") {
      add(tr("Edit the code", "Éditer le code"), "E", () => editSelected(), node.name);
      add(tr("Open beside the editor", "Ouvrir à côté de l'éditeur"), "⇧E", () => openBeside(), node.name);
      add(tr("Recipe settings", "Réglages de la recipe"), "S", () => settingsForSelected(), node.name);
    }
    if (node.kind === "dataset" && !node.foreign) {
      add(tr("Dataset settings", "Réglages du dataset"), "S", () => settingsForSelected(), node.name);
      add(tr("First rows", "Premières lignes"), "D", () => settingsForSelected({ data: true }), node.name);
      if (node.subType === "Snowflake") add(tr("Query in the SQL console", "Interroger dans la console SQL"), "", () => queryTable(node.name), node.name);
      add(tr("New recipe from here", "Nouvelle recipe à partir d'ici"), "N", () => compose("recipe"), node.name);
    }
    if (!node.foreign && (node.kind === "recipe" || node.kind === "dataset")) {
      add(tr("Rename…", "Renommer…"), "F2", () => renameSelected(), node.name);
    }
    if (!node.foreign) {
      add(tr("Copy the Legato link", "Copier le lien Legato"), "", () => copyText(linkTo(node)), tr("the command that opens this object", "la commande qui ouvre cet objet"));
      add(tr("Change zone…", "Changer de zone…"), "", () => focusZone(), node.name);
      add(tr("Delete…", "Supprimer…"), tr("Del", "Suppr"), () => deleteSelected(), node.name);
    }
    add(tr("Frame the lineage", "Cadrer le lineage"), "L", () => showLineage(), node.name);
    add(tr("Isolate the lineage", "Isoler le lineage"), "I", () => enterIsolation(), node.name);
    if (node.kind === "dataset" && !node.foreign) add(tr("Column lineage", "Lineage des colonnes"), "⇧L", () => openColumns(node.id), node.name);
    add(tr("Open in DSS", "Ouvrir dans DSS"), "", () => window.open(dssURL(node), "_blank", "noopener"), node.name);
  }

  if (state.project) {
    add(tr("New dataset", "Nouveau dataset"), "⇧N", () => compose("dataset"));
    add(tr("Build durations", "Durées de build"), "", () => showTimings());
    add(tr("Recent changes", "Changements récents"), "H", () => showChanges());
    for (const inst of comparableInstances()) {
      add(tr(`Compare with ${inst.name}`, `Comparer à ${inst.name}`), "", () => startCompare(inst.name), inst.url);
    }
    if (view.matches && view.matches.size > 1) {
      add(tr("Select the lit objects", "Sélectionner les objets allumés"), "", () => selectLit(), tr(`${view.matches.size} objects`, `${view.matches.size} objets`));
    }
    if (isMultiOpen()) {
      add(tr("Change the selection's storage", "Changer le stockage de la sélection"), "S", () => storageMulti());
    }
    add(tr("Refresh the flow", "Rafraîchir le flow"), "R", () => loadFlow(state.project, { refresh: true }));
    add(tr("Fit to screen", "Ajuster à l'écran"), "F", () => view.fit());
    add(tr("Search a column…", "Chercher une colonne…"), ":", () => openPalette(":"));
    add(tr("Search a scenario…", "Chercher un scénario…"), "*", () => openPalette("*"));
    add(tr("Project scenarios", "Scénarios du projet"), "A", () => openScenariosPanel());
    add(tr("Project variables", "Variables du projet"), "V", () => openProjectVariables());
    add(tr("Project documentation", "Documentation du projet"), "", () => openProjectDocs(), tr("export as an HTML page, Markdown or SVG", "exporter en page HTML, en Markdown ou en SVG"));
    add("Console SQL", "Q", () => toggleConsole(), tr("write a query and send it to Snowflake", "écrire une requête et l'envoyer à Snowflake"));
  }
  // Not gated on a project: the code search covers the instance, and it is the
  // one thing here that is worth doing before choosing where to look.
  add(tr("Search in the code…", "Chercher dans le code…"), "$", () => openPalette("$"),
      tr("in the recipes of the whole instance", "dans les recipes de toute l'instance"));
  add(tr("Light / dark theme", "Thème clair / sombre"), "T", () => toggleTheme());
  add(tr("Keyboard shortcuts", "Raccourcis clavier"), tr("Ctrl+Shift+?", "Ctrl+Maj+?"), () => openShortcuts());
  add(tr("Guided tour", "Visite guidée"), "", () => beginTour(), tr("the flow, the lineage, the code and the search, on this project", "le flow, le lineage, le code et la recherche, sur ce projet"));
  add(tr("Settings", "Réglages"), "Ctrl+,", () => settings.open());
  add(tr("Home", "Accueil"), tr("Esc", "Échap"), () => goHome());

  // The project's scenarios. Their id is in the subtitle rather than on the
  // row: DSS lets a scenario be called « Nightly build » and identified as
  // `NIGHTLY_BUILD`, one searches with either, and the name is what is read. The
  // state is there too, which makes « inactive » searchable — the question one
  // asks before a deployment.
  for (const s of scenariosLoaded()?.scenarios || []) {
    const trigger = (s.triggers || [])[0];
    const bits = [];
    if (s.id !== s.name) bits.push(s.id);
    if (!s.active) bits.push(tr("inactive", "inactif"));
    bits.push(trigger ? (trigger.summary || trigger.type) : tr("no trigger", "sans déclencheur"));
    if ((s.builds || []).length) bits.push(tr(`${s.builds.length} object(s)`, `${s.builds.length} objet(s)`));
    out.push({
      kind: "scenario",
      label: s.name || s.id,
      sub: bits.join(" · "),
      weight: s.active ? 1 : 0.8,
      run: () => openScenario(s.id),
    });
  }
  // And those whose definition could not be read. They exist, they carry a name,
  // and hiding them would answer « no scenario matches » to someone typing the
  // name of a scenario that is there.
  for (const l of scenariosLoaded()?.lost || []) {
    out.push({
      kind: "scenario",
      label: l.ref,
      sub: l.reason,
      weight: 0.7,
      run: () => openScenario(l.ref),
    });
  }

  // What the code search found. These carry their own rank: the server matched
  // inside the recipe's source, which is not on the row, so letting the palette
  // score the row against the query would rank the answer by the wrong string.
  if (kind === "code" && state.codeSearch?.res) {
    const res = state.codeSearch.res;
    const hits = res.hits || [];
    hits.forEach((hit, i) => {
      const line = hit.lines[0];
      const where = line ? `${line.n}: ${line.before}${line.match}${line.after}` : "";
      out.push({
        kind: "code",
        label: hit.ref,
        sub: hit.count > 1 ? `${hit.count} fois · ${where}` : where,
        // The server's order, kept: it ranked these, and the row is not what
        // it matched.
        rank: hits.length - i,
        // Opening the editor is the follow-through: you searched the code, so
        // the code is what you want to be looking at. It waits for the flow,
        // because reaching the object may mean loading another project first.
        run: () => revealRef(hit.ref, hit.project, hit.name).then((node) => node && editSelected(node)),
      });
    });
    // What the search does not cover, said where the search is. There is no
    // other screen that would say it.
    if (res.lost?.length) {
      out.push({
        kind: "code",
        label: tr(`What the search does not cover · ${res.lost.length}`, `Ce que la recherche ne couvre pas · ${res.lost.length}`),
        sub: res.lost.slice(0, 2).map((l) => `${l.ref} — ${l.reason}`).join(" · "),
        rank: 0.4,
        run: () => toast(res.lost.map((l) => `${l.ref} : ${l.reason}`).join("\n"), true),
      });
    }
    if (res.matched > hits.length) {
      out.push({
        kind: "code",
        label: tr(`${res.matched} recipes contain « ${q} »`, `${res.matched} recipes contiennent « ${q} »`),
        sub: tr(`the first ${hits.length} are listed`, `les ${hits.length} premières sont listées`),
        rank: 0.5,
        run: () => lightCodeHits(res),
      });
    }
    if (hits.length > 1) {
      out.push({
        kind: "code",
        pinned: true,
        label: tr(`Light on the flow the ${res.matched} recipes that contain « ${q} »`, `Allumer sur le flow les ${res.matched} recipes qui contiennent « ${q} »`),
        sub: res.progress.done ? "" : tr(`incomplete index: ${res.progress.read} of ${res.progress.total} recipes`, `index incomplet : ${res.progress.read} recipes sur ${res.progress.total}`),
        run: () => lightCodeHits(res),
      });
    }
  }

  // The objects of the flow on screen. Weighted just under the commands so that
  // a word matching both shows the verb first — there is one "Supprimer" and
  // there may be four hundred datasets.
  for (const n of state.flow?.nodes || []) {
    out.push({
      kind: n.kind === "recipe" ? "recipe" : "dataset",
      label: n.id,
      sub: (n.operation || n.subType || n.kind) + (n.foreign ? tr(" · from another project", " · d'un autre projet") : ""),
      weight: 1,
      run: () => {
        view.select(n.id);
        focusNode(state.nodeById.get(n.id));
      },
    });
  }

  // And the query itself, left on the flow: when it matches more than one
  // object, the palette's footer offers to light them all rather than pick
  // one — the old filter field, as a part of the search that replaced it.
  // Only when a kind of object is what is being searched: a command or a
  // project is not something the flow can be filtered on.
  if (q && (kind === null || kind === "dataset" || kind === "recipe")) {
    const count = filterNodes(q, kind).size;
    if (count > 1) {
      out.push({
        pinned: true,
        label: tr(`Light everything that answers « ${q} »`, `Allumer tout ce qui répond à « ${q} »`),
        sub: tr(`${count} objects`, `${count} objets`),
        run: () => showFilter(q, kind),
      });
    }
  }

  // Columns, one entry per name rather than per dataset: what the flow can
  // show is the datasets a column runs through, and that is one answer for
  // `montant`, not eleven.
  if (kind === "column") {
    const datasets = new Map();
    for (const [dataset, columns] of state.columns.byDataset) {
      for (const c of columns) {
        const name = c.name || "";
        if (!name) continue;
        const key = name.toLowerCase();
        let hit = datasets.get(key);
        if (!hit) datasets.set(key, (hit = { name, type: c.type || "", in: [] }));
        hit.in.push(dataset);
      }
    }
    for (const c of datasets.values()) {
      out.push({
        kind: "column",
        label: colName(c.name),
        sub: c.in.length === 1 ? c.in[0] : `${c.in.length} datasets`,
        weight: 1,
        run: () => showColumnSearch(c.name),
      });
    }
  }

  for (const p of state.projects) {
    out.push({
      kind: "project",
      label: p.projectKey,
      sub: p.name || "",
      weight: p.projectKey === state.project ? 0.5 : 0.9,
      run: () => loadFlow(p.projectKey),
    });
  }
  return out;
}

// The two panels whose init went out with the palette rewrite. Without them the
// editor's "Ouvrir dans DSS" led nowhere and closing it left the inspector
// hidden, and a rename or a settings save did not reload the flow it had just
// changed — all silently, because an uninitialised module still renders.
initEditor({
  dssURL,
  onClosed: returnToInspector,
  // Every link to the recipe changed id with it, so the flow is read again —
  // with the editor left where it is, on the buffer it holds.
  onRenamed: (node, was) => {
    toast(tr(`${was.name} renamed to ${node.name}`, `${was.name} renommée en ${node.name}`));
    state.editorNode = node;
    if (state.project && !state.isolated) loadFlow(state.project, { refresh: true, keep: { select: node.id } });
  },
  // The editor compares one recipe to another instance on its own, without a
  // flow comparison having to run. What it does not own is the instance list or
  // the menu to pick from it, so both are handed to it.
  instancesToCompare: comparableInstances,
  openInstanceMenu: openMenu,
  // The band under the code names the variables it uses; the project's own
  // panel is one click from there, and closing it comes back to the recipe.
  // The recipe on screen, kept beside the next one opened.
  onKeepBeside: () => openBeside(state.editorNode),
  // A saved recipe is not what the side read, when it is the same one.
  onSaved: (recipe) => {
    const ref = shownReference();
    if (ref && ref.instance === recipe.instance && ref.project === recipe.project && ref.name === recipe.name) refreshReference();
  },
  // The recipe's own output, open as columns beside the code.
  onOpenColumns: () => (state.colLineage ? leaveColumns() : openColumns()),
  onOpenVariables: () => {
    const node = state.editorNode;
    openProjectVariables(node ? () => editSelected(node) : null);
  },
});

// A rename changes every id in the flow that named the dataset, and a new
// connection changes how its card is drawn — so both end in a reload rather than
// in a patched-up view. It is one request, and it is the only way the window can
// be sure it is showing the project rather than its memory of it.
initDatasetPanel({
  onDismissed: returnToInspector,
  onRenamed: (oldName, newName) => {
    toast(tr(`${oldName} renamed to ${newName}`, `${oldName} renommé en ${newName}`));
    // The reload reads the definitions again with the flow: the inspector
    // shows the new address under the new name, not the old one — and the
    // selection follows the dataset to its new id.
    if (state.project) loadFlow(state.project, { refresh: true, keep: { select: newName } });
  },
  onSaved: () => {
    if (state.project) loadFlow(state.project, { refresh: true });
  },
  // The same two things the editor needs to compare against another instance:
  // the list, and the menu to pick from it. Neither belongs to a panel about one
  // object.
  instancesToCompare: comparableInstances,
  openInstanceMenu: openMenu,
});

function editSelected(node = view.selected, { history = false, settings = false, then = null } = {}) {
  if (!node || node.kind !== "recipe") return;
  state.editorNode = node;
  morph(() => {
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeComposer();
    el.inspector.hidden = true;
    openEditor(node, { history, settings });
    then?.();
  });
}

// ---- a recipe beside the editor ----
//
// Read-only and kept when the editor changes recipe or closes, so that the one
// to compare against can stay while the other is picked on the flow
// (reference.js).

initReference({
  where: { instance: () => state.instance, project: () => state.project },
  onSwap: editReference,
});

// openBeside shows a recipe next to the editor: the one asked for, the selected
// one, or the one the editor holds.
function openBeside(node = view.selected) {
  if (node?.kind !== "recipe") node = isEditorOpen() ? state.editorNode : null;
  if (!node) return;
  openReference(node);
}

// editReference puts the recipe on the side in the editor, and what the editor
// had on the side in its place: editing both is one at a time, and this is the
// way from one to the other.
function editReference() {
  const ref = shownReference();
  if (!ref) return;
  const node = ref.instance === state.instance && ref.project === state.project
    ? state.nodeById.get(ref.name) : null;
  if (node?.kind !== "recipe") {
    toast(tr(`${ref.name} is not in the flow shown: open its project to edit it.`, `${ref.name} n'est pas dans le flow affiché : ouvrez son projet pour l'éditer.`));
    return;
  }
  const was = isEditorOpen() ? state.editorNode : null;
  // Inside the morph, which asks about unsaved code first: a "stay" there must
  // leave the side as it was.
  editSelected(node, {
    then: () => {
      if (!was) closeReference();
      else if (was.id !== node.id) openReference(was);
    },
  });
}

// openProjectVariables puts the project's variables in the seat. `back` is
// what closing it returns to, when that is not the inspector.
function openProjectVariables(back = null) {
  if (!state.project) {
    toast(tr("Open a project first.", "Ouvrez un projet d'abord."));
    return;
  }
  morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeComposer();
    closeRemovePanel();
    closeStoragePanel();
    closeDocsPanel();
    el.inspector.hidden = true;
    openVariablesPanel({ from: back });
  });
}

// openProjectDocs puts the export of the project's documentation in the seat.
function openProjectDocs() {
  if (!state.project) {
    toast(tr("Open a project first.", "Ouvrez un projet d'abord."));
    return;
  }
  morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeComposer();
    closeRemovePanel();
    closeStoragePanel();
    el.inspector.hidden = true;
    openDocsPanel();
  });
}

initDocs({ onDismissed: returnToInspector });

initVariables({
  onDismissed: returnToInspector,
  // A recipe open behind the panel resolves its variables again when it
  // comes back; nothing else on screen shows a value.
  onSaved: () => refreshVariables(),
});

// returnToInspector gives the seat back to what a working panel was opened
// from: one object, or the selection. Every way out of the settings, the
// composer and the removal panel ends here — the cross used to leave an empty
// seat where Escape brought the inspector back.
function returnToInspector() {
  // The inspector describes a flow object that is out of sight under the
  // columns, and it would sit over their right edge; leaving them gives it back.
  if (state.colLineage) return;
  if (view.selected || isMultiOpen()) el.inspector.hidden = false;
}

// ---- renaming ----
//
// The name at the top of whatever shows the object is where it is renamed
// (rename.js): the inspector's, the editor's, a dataset's settings. F2 and the
// menu go to the one on screen.

function renamable(node) {
  const inst = state.instances.find((i) => i.name === state.instance);
  return !!node && !node.foreign && (node.kind === "recipe" || node.kind === "dataset") &&
    !!inst?.writable && !state.isolated;
}

const inspRename = wireInlineRename(el.inspName, {
  // The inspector's heading also names a scenario; only an object of the flow
  // is renamed from it.
  allowed: () => !$("insp-node").hidden && renamable(view.selected),
  name: () => view.selected?.name || "",
  commit: (next) => renameNode(view.selected, next),
});

function renameSelected() {
  if (isEditorOpen()) return renameInEditor();
  if (isDatasetPanelOpen()) return renameInDatasetPanel();
  const node = view.selected;
  if (!node) return;
  if (!renamable(node)) {
    toast(node.foreign ? tr(`${node.name} belongs to project ${node.foreign}: rename it from there.`, `${node.name} appartient au projet ${node.foreign} : à renommer depuis là.`)
      : tr(`${node.name} cannot be renamed here.`, `${node.name} ne peut pas être renommé ici.`));
    return;
  }
  el.inspector.hidden = false;
  inspRename.start();
}

// renameNode is the inspector's rename: the same requests as the panels', and
// the flow read again with the selection moved to the new id — every edge
// named the old one.
async function renameNode(node, newName) {
  if (!node) return;
  const { project, name } = addressOf(node, state.project);
  const path = node.kind === "recipe" ? "/api/recipe/rename" : "/api/dataset/rename";
  try {
    await apiPost(path, { instance: state.instance, project, name, newName });
  } catch (err) {
    toast(tr(`Rename refused: ${err.message}`, `Renommage refusé : ${err.message}`), true);
    return;
  }
  toast(tr(`${name} renamed to ${newName}`, `${name} renommé en ${newName}`));
  const id = node.id.slice(0, node.id.length - name.length) + newName;
  loadFlow(state.project, { refresh: true, keep: { select: id } });
}

// ---- creating ----
//
// The composer takes the same place as the editor and the settings panel, and
// for the same reason they take it from each other: three panels stacked over
// the same flow would leave it unclear which one the next keystroke belongs to.
//
// It opens on the selection. Asking for a recipe with a dataset selected means
// deriving from that dataset — there is no other thing it could mean — so the
// selection arrives as the first input rather than as a question.
async function compose(kind) {
  if (!state.project) {
    toast(tr("Open a project first.", "Ouvrez un projet d'abord."));
    return;
  }
  // A selection of several composes from all its datasets at once.
  const from = isMultiOpen()
    ? multiIds().map((id) => state.nodeById.get(id)).filter(Boolean)
    : view.selected;
  // The morph goes to the panel's final shape only if the draft is in it, so
  // the draft is given a moment to arrive first. A moment and no more: a slow
  // instance should not make N feel dead, and past it the panel opens on
  // « Proposition… » and grows when the answer comes, as it did before.
  const pending = draftFor(kind, from);
  if (pending) await Promise.race([pending.catch(() => {}), new Promise((r) => setTimeout(r, 400))]);
  framePending = true;
  morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    el.inspector.hidden = true;
    openComposer({ kind, from, existing: ownDatasets(), pending });
  });
}

// The first proposal of a composition is framed, the ones that follow are not:
// it arrives with the server's draft, after the panel has opened, and every
// later one answers a keystroke or a shift-click — moving the view under
// someone typing a name or picking cards would take the canvas from them.
let framePending = false;

// ownDatasets is what the output field can name: this project's own datasets,
// each with the recipe that writes it when there is one. DSS gives a dataset
// exactly one producer, so that second half is what tells the panel, before
// anything is sent, that a name is spoken for.
function ownDatasets() {
  const flow = state.flow;
  if (!flow) return [];
  const writers = new Map();
  for (const e of flow.edges || []) {
    const from = state.nodeById.get(e.from);
    if (from && from.kind === "recipe") writers.set(e.to, from.name);
  }
  return (flow.nodes || [])
    .filter((n) => n.kind === "dataset" && !n.foreign)
    .map((n) => ({ name: n.id, writtenBy: writers.get(n.id) || "" }));
}

initComposer({
  onDismissed: returnToInspector,
  // A creation changes the shape of the flow, so the flow is fetched again
  // rather than patched: what was created has a place in a layout this window
  // has not computed. The new object is then selected, because the next thing
  // anyone does with it is look at it.
  onCreated: async (created) => {
    // Three different things can have happened, and the toast is the only place
    // they are told apart: a dataset alone, a dataset and the recipe that writes
    // it, or a recipe that writes a dataset which was already there.
    // A dataset imported from a table has its columns read from the table; when
    // that could not be done the toast says why, in the warning colour.
    toast(
      created.reused
        ? tr(`${created.recipe} created, it writes ${created.name}`, `${created.recipe} créée, elle écrit ${created.name}`)
        : created.recipe
        ? tr(`${created.name} and ${created.recipe} created`, `${created.name} et ${created.recipe} créés`)
        : created.schemaNote
        ? `${created.name} ${created.schemaNote}`
        : created.columns
        ? tr(`${created.name} created · ${created.columns} columns read from the table`, `${created.name} créé · ${created.columns} colonnes lues dans la table`)
        : tr(`${created.name} created`, `${created.name} créé`),
      !!created.schemaNote
    );
    view.setGhosts(null);
    await loadFlow(state.project, { refresh: true });
    view.select(created.name);
    const node = state.nodeById.get(created.name);
    if (node) view.centerOn(node);
  },
  // Every keystroke in the panel moves what the flow is showing: the ghost is
  // the proposal, and it has to be the current one to be worth drawing.
  onChanged: () => {
    view.setGhosts(composerPreview());
    if (!isComposerOpen()) framePending = false;
    else if (framePending && view.frameGhosts()) framePending = false;
  },

  // Which zone the new objects will be filed into: the flow's pick among their
  // inputs' zones (the same one it draws the ghosts in). `mixed` says the inputs
  // disagreed, so the panel can say the choice was made for them.
  zoneOf: (ids) => {
    const nodes = (ids || []).map((id) => state.nodeById.get(id)).filter(Boolean);
    const id = view.outputZone(nodes);
    if (!id) return null;
    const mixed = nodes.some((n) => (n.zone || "default") !== id);
    const zone = (view.zones || []).find((z) => z.id === id);
    return { id, mixed, name: zone ? zone.name || id : id };
  },
});

// Shift-click on the flow adds or removes an object from whichever panel is
// asking for a set — the composer's inputs, or what a deletion would take. When
// neither is open it is an ordinary click, so the gesture costs nothing the rest
// of the time.
view.on("hover", (node) => {
  previewNodeLineage(node);
});

// Pointing at a card draws its lineage in waves, as pointing at a zone does,
// but only as far as its zone and the shortcuts on its border: the click is
// what follows it out.
// The walk is kept per card for as long as the flow it was walked on.
const nodeReach = { adj: null, byId: new Map() };
function previewNodeLineage(node) {
  if (!node || state.jobView) {
    view.setNodePreview(null);
    return;
  }
  if (nodeReach.adj !== state.adj) {
    nodeReach.adj = state.adj;
    nodeReach.byId.clear();
  }
  // A proxy is walked in the zone it is drawn in, not its object's: that is
  // the zone the pointer is in, and a source alone in a zone of sources has
  // nothing else to show — its readers are all elsewhere, beside its proxies.
  const zone = node.proxy ? node.host : node.zone || "";
  const key = node.proxy ? "\u0000" + node.proxy : node.id;
  let ids = nodeReach.byId.get(key);
  if (!ids) {
    ids = walkLineage(node.id, zone);
    nodeReach.byId.set(key, ids);
  }
  view.setNodePreview(node, ids);
}

view.on("pick", (node) => {
  if (toggleInput(node)) {
    view.setGhosts(composerPreview());
    return;
  }
  if (toggleTarget(node)) {
    view.setDoomed(removePreview());
    return;
  }
  if (toggleStorageTarget(node)) return;
  if (!node) return;
  // Otherwise shift-click builds a selection of several, starting from the
  // one already selected: selecting a card and then shift-clicking a second
  // is how anyone picks two.
  const ids = currentSelection();
  const i = ids.indexOf(node.id);
  if (i >= 0) ids.splice(i, 1);
  else ids.push(node.id);
  setSelection(ids);
});

// A shift-drag boxes cards. While a deletion is being prepared the box feeds
// it, as a shift-click does; otherwise it joins the selection.
view.on("marquee", (nodes) => {
  if (!nodes.length) return;
  if (addTargets(nodes)) return;
  if (addStorageTargets(nodes)) return;
  const ids = currentSelection();
  for (const n of nodes) if (!ids.includes(n.id)) ids.push(n.id);
  setSelection(ids);
});

// ---- several objects at once ----

function currentSelection() {
  if (isMultiOpen()) return multiIds();
  return view.selected ? [view.selected.id] : [];
}

// setSelection is the one way the selection changes size. Two or more is the
// multi panel; one is an ordinary selection; none is nothing selected.
function setSelection(ids) {
  if (ids.length >= 2) {
    // The panels that are about one object step aside, as they do when
    // another object is selected.
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeScenario();
    closeZonePanel();
    view.setZoneSelection([]);
    view.setMulti(ids);
    showMulti(ids);
    lightSelectionLineage(ids);
    return;
  }
  if (isMultiOpen()) {
    hideMulti();
    view.setMulti([]);
  }
  view.select(ids[0] || null);
}

// selectLit takes what the flow has lit — a filter, a lineage, a scenario's
// objects — as the selection: the way to "every dataset of this study" is to
// find them first, then act on them.
function selectLit() {
  const lit = view.matches ? [...view.matches].filter((id) => state.nodeById.has(id)) : [];
  if (lit.length < 2) {
    toast(tr("First light at least two objects — a filter, a lineage, a scenario.", "Allumez d'abord au moins deux objets — un filtre, un lineage, un scénario."));
    return;
  }
  setSelection(lit);
  toast(tr(`${lit.length} objects selected`, `${lit.length} objets sélectionnés`));
}

initMulti({
  nodeById: (id) => state.nodeById.get(id),
  zones: () => state.flow?.zones || [],
  colorOf: (kind) => nodeColor(kind),
  onChange: (ids) => morph(() => setSelection(ids)),
  onFocus: (id) => {
    const node = state.nodeById.get(id);
    if (node) view.centerOn(node, Math.max(view.scale, 1));
  },
  onBuild: (mode, ids) => startBuild(mode, ids),
  onCompose: () => compose("recipe"),
  onDelete: (nodes) => morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeComposer();
    el.inspector.hidden = true;
    openRemoveFor(nodes);
  }),
  onStorage: (nodes) => morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeComposer();
    closeRemovePanel();
    el.inspector.hidden = true;
    openStorageFor(nodes);
  }),
  onMoved: async (res, ids) => {
    if (res) {
      const n = res.moved.length;
      const known = (state.flow?.zones || []).find((z) => z.id === res.zone);
      toast(tr(`${n} object${n > 1 ? "s" : ""} moved to ${res.name || known?.name || res.zone}`, `${n} objet${n > 1 ? "s" : ""} déplacé${n > 1 ? "s" : ""} vers ${res.name || known?.name || res.zone}`));
    }
    // A zone change moves every zone's layout, so this is a reload; the
    // selection is carried across it by loadFlow.
    if (state.project) await loadFlow(state.project, { refresh: true });
  },
  writable: () => {
    const inst = state.instances.find((i) => i.name === state.instance);
    return inst && !inst.writable
      ? [false, tr(`Instance ${inst.name} is read-only: its objects are changed from the design node.`, `L'instance ${inst.name} est en lecture seule : ses objets se modifient depuis le nœud de design.`)]
      : [true, ""];
  },
});

// ---- where datasets live ----

initStoragePanel({
  onDismissed: returnToInspector,
  // complete: every write went through, and the panel has nothing left to
  // say. Otherwise it stays, over the reloaded flow, with what was refused.
  onApplied: async (res, complete) => {
    const n = res.done;
    toast(tr(`Storage changed for ${n} dataset${n > 1 ? "s" : ""}`, `Stockage modifié pour ${n} dataset${n > 1 ? "s" : ""}`), !complete);
    if (complete) {
      morph(() => {
        closeStoragePanel();
        returnToInspector();
      });
    }
    if (state.project) await loadFlow(state.project, { refresh: true });
  },
});

// ---- deleting ----

function deleteSelected() {
  if (isMultiOpen()) {
    deleteMulti();
    return;
  }
  const node = view.selected;
  if (!node) {
    toast(tr("Select an object to delete.", "Sélectionnez un objet à supprimer."));
    return;
  }
  morph(() => {
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeComposer();
    el.inspector.hidden = true;
    openRemovePanel(node);
  });
}

initRemovePanel({
  onDismissed: returnToInspector,
  onRemoved: async (res) => {
    const n = res.deleted.length;
    toast(tr(`${n} object${n > 1 ? "s" : ""} deleted${res.dropData ? ", tables included" : ""}`, `${n} objet${n > 1 ? "s" : ""} supprimé${n > 1 ? "s" : ""}${res.dropData ? ", tables comprises" : ""}`));
    view.setDoomed(null);
    view.select(null);
    if (state.project) await loadFlow(state.project, { refresh: true });
  },
  onChanged: () => view.setDoomed(removePreview()),
});

// ---- a recipe's inputs ----
//
// Read off the flow's edges, which is what the recipe declares; written by the
// server on a fresh read of the recipe. The list on screen is the flow's, so
// after a change the flow is reloaded and the list follows it.

let inputsArmed = null;
let inputsArmTimer = null;

function recipeInputs(node) {
  return (state.flow?.edges || []).filter((e) => e.to === node.id).map((e) => e.from);
}

function renderInputsBox(node) {
  const show = node && node.kind === "recipe" && !node.foreign;
  el.inputsBox.hidden = !show;
  if (!show) return;
  disarmInputs();
  const inst = state.instances.find((i) => i.name === state.instance);
  const writable = !inst || inst.writable !== false;
  const inputs = recipeInputs(node);
  el.inputsList.innerHTML = inputs.map((ref) => {
    const n = state.nodeById.get(ref);
    return `<li class="multi-item" data-ref="${escapeHTML(ref)}">
      <span class="multi-dot" style="background:${nodeColor(n?.kind || "dataset")}" aria-hidden="true"></span>
      <button class="multi-name" type="button">${softBreak(n?.name || ref)}</button>
      ${writable && inputs.length > 1 ? `<button class="btn-icon multi-drop" type="button" aria-label="${tr(`Remove ${escapeHTML(ref)} from the inputs`, `Retirer ${escapeHTML(ref)} des entrées`)}">
        <svg width="10" height="10" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>
        </svg>
      </button>` : ""}
    </li>`;
  }).join("");
  // Only what can be read without making a loop: not an input already, not
  // the recipe's own outputs or anything downstream of them.
  const below = downstream(node.id);
  el.inputsDatasets.innerHTML = (state.flow?.nodes || [])
    .filter((n) => n.kind === "dataset" && !inputs.includes(n.id) && !below.has(n.id))
    .map((n) => `<option value="${escapeHTML(n.id)}"></option>`).join("");
  el.inputsAdd.value = "";
  el.inputsAdd.disabled = !writable;
  el.inputsAdd.closest(".zone-row").hidden = !writable;
  setInputsNote("");
}

function downstream(id) {
  const next = new Map();
  for (const e of state.flow?.edges || []) {
    if (!next.has(e.from)) next.set(e.from, []);
    next.get(e.from).push(e.to);
  }
  const seen = new Set();
  const stack = [id];
  while (stack.length) {
    for (const m of next.get(stack.pop()) || []) {
      if (!seen.has(m)) { seen.add(m); stack.push(m); }
    }
  }
  return seen;
}

function disarmInputs() {
  inputsArmed = null;
  clearTimeout(inputsArmTimer);
  for (const li of el.inputsList.querySelectorAll(".armed")) li.classList.remove("armed");
}

function setInputsNote(text, kind = "") {
  el.inputsNote.hidden = !text;
  el.inputsNote.textContent = text;
  el.inputsNote.className = "build-note" + (kind ? " " + kind : "");
}

async function changeInputs({ add = [], remove = [] }) {
  const node = view.selected;
  if (!node) return;
  setInputsNote(tr("Saving…", "Enregistrement…"), "running");
  try {
    const res = await apiPost("/api/recipe/inputs", {
      instance: state.instance, project: state.project, name: node.id, add, remove,
    });
    const what = add.length ? tr(`${add.join(", ")} added to the inputs`, `${add.join(", ")} ajouté aux entrées`) : tr(`${remove.join(", ")} removed from the inputs`, `${remove.join(", ")} retiré des entrées`);
    toast(`${node.name} : ${what}`);
    await loadFlow(state.project, { refresh: true });
    view.select(node.id);
    // After the reload re-rendered the box: what the write left to do.
    if (res.notes?.length) setInputsNote(res.notes.join(" "), "");
  } catch (err) {
    setInputsNote(err.message, "failed");
  }
}

el.inputsList.addEventListener("click", (e) => {
  const li = e.target.closest(".multi-item");
  if (!li) return;
  const ref = li.dataset.ref;
  if (!e.target.closest(".multi-drop")) {
    const n = state.nodeById.get(ref);
    if (n) view.centerOn(n, Math.max(view.scale, 1));
    return;
  }
  // Armed, then done: the code may well still read it.
  if (inputsArmed !== ref) {
    disarmInputs();
    inputsArmed = ref;
    li.classList.add("armed");
    setInputsNote(tr(`Click × again to remove ${ref} from the recipe's inputs. Its code is not changed.`, `Cliquer encore sur × pour retirer ${ref} des entrées de la recipe. Son code n'est pas modifié.`), "failed");
    inputsArmTimer = setTimeout(() => { disarmInputs(); setInputsNote(""); }, 6000);
    return;
  }
  disarmInputs();
  changeInputs({ remove: [ref] });
});

el.inputsAdd.addEventListener("keydown", (e) => {
  if (e.key !== "Enter") return;
  e.preventDefault();
  const ref = el.inputsAdd.value.trim();
  if (!ref) return;
  if (!state.nodeById.has(ref)) {
    setInputsNote(tr(`${ref} is not a dataset of this flow.`, `${ref} n'est pas un dataset de ce flow.`), "failed");
    return;
  }
  changeInputs({ add: [ref] });
});

// ---- zones ----
//
// A zone is a partition the project's authors made on purpose, and the layout
// follows it to the letter — so an object in the wrong zone is laid out with
// work that is not its own, and the dependency that matters is demoted to a thin
// line between two boxes. Which makes this a one-gesture fix, in the place where
// the object is being looked at.

function renderZoneBox(node) {
  const zones = state.flow?.zones || [];
  const movable = node && !node.foreign;
  el.zoneBox.hidden = !movable;
  el.zoneNote.hidden = true;
  el.zoneNewRow.hidden = true;
  if (!movable) return;

  const current = node.zone || "";
  el.zoneEdit.hidden = !zones.some((z) => z.id === current);
  const options = zones
    .map((z) => `<option value="${escapeHTML(z.id)}"${z.id === current ? " selected" : ""}>${escapeHTML(z.name || z.id)}</option>`)
    .join("");
  // A project with no zones still gets the control: the first zone has to be
  // creatable from somewhere, and this is where someone is standing when they
  // decide two halves of a flow are two things.
  const none = current ? "" : tr(`<option value="" selected>Default zone</option>`, `<option value="" selected>Zone par défaut</option>`);
  el.zoneSelect.innerHTML = none + options + tr(`<option value="__new__">New zone…</option>`, `<option value="__new__">Nouvelle zone…</option>`);
}

async function moveToZone({ zone = "", newZone = "" }) {
  const node = view.selected;
  if (!node) return;
  el.zoneSelect.disabled = true;
  el.zoneNote.hidden = false;
  el.zoneNote.className = "build-note";
  el.zoneNote.textContent = tr("Moving…", "Déplacement…");
  try {
    const res = await apiPost("/api/zone/move", {
      instance: state.instance,
      project: state.project,
      zone,
      newZone,
      objects: [node.id],
    });
    // Named rather than identified: a zone's id is a slug nobody chose, and the
    // toast is the only confirmation this move gets.
    const known = (state.flow?.zones || []).find((z) => z.id === res.zone);
    toast(tr(`${node.name} moved to ${res.name || known?.name || res.zone}`, `${node.name} déplacé vers ${res.name || known?.name || res.zone}`));
    // The whole layout changes when an object changes zone — every zone is laid
    // out on its own and then placed against the others — so this is a reload,
    // not a repaint. The selection is restored on the other side.
    const keep = node.id;
    await loadFlow(state.project, { refresh: true });
    view.select(keep);
  } catch (err) {
    el.zoneNote.className = "build-note warn";
    el.zoneNote.textContent = err.message;
  } finally {
    el.zoneSelect.disabled = false;
  }
}

// ---- editing a zone ----

// zoneMembers is what a zone holds, read off the flow on screen. The default
// zone is spelled "" by the objects DSS lists in no zone and "default" by an
// instance that lists it: both are the same box.
function zoneMembers(id) {
  const nodes = state.flow?.nodes || [];
  return nodes.filter((n) => !n.foreign &&
    ((n.zone || "") === id || (id === "default" && !n.zone)));
}

function editZone(zone) {
  if (!zone) return;
  selectZones([zone.id || ""]);
}

// selectZones is the zone selection's one way in: one zone to edit, several to
// act on at once, none to close. It is to the map what setSelection is to the
// cards, and the two never hold anything at the same time — the inspector
// shows one or the other.
function selectZones(ids) {
  const boxes = state.flow?.zones || [];
  const known = [...new Set(ids)].map((id) => boxes.find((z) => (z.id || "") === id)).filter(Boolean);
  if (!known.length) {
    view.setZoneSelection([]);
    if (isZonePanelOpen()) closeInspector();
    return;
  }
  closeEditor();
  closeDatasetPanel();
  closeVariablesPanel();
  closeDocsPanel();
  closeComposer();
  closeRemovePanel();
  closeStoragePanel();
  // Nothing selected among the cards while zones are: the inspector is about
  // the zones.
  if (view.selected || isMultiOpen()) setSelection([]);
  closeScenario();
  view.setZoneSelection(known.map((z) => z.id || ""));
  openZonePanel(known);
  lightZoneLineage(known);
}

// lightZoneLineage does for zones what a click does for a card: it lights the
// lineage of everything they hold, and
// greys the rest. On the map the map stays: the zones it reaches keep their
// strength, the links it runs along carry it, and the others recede.
function lightZoneLineage(zones, { announce = false } = {}) {
  const ids = zones.flatMap((z) => zoneMembers(z.id || "").map((n) => n.id));
  if (state.jobView || !ids.length) {
    clearLineage();
    return;
  }
  state.critical = null;
  state.filter = null;
  state.columnSearch = null;
  state.scenarioLit = null;
  state.lineage = {
    id: ids[0], ids,
    zones: zones.map((z) => z.name || tr("Default zone", "Zone par défaut")),
  };
  const count = view.setMatches(walkLineages(ids), { keepMap: true, origins: ids });
  renderPill();
  if (announce) {
    toast(tr(`${count - ids.length} object(s) upstream and downstream of ${zones.length > 1 ? `${zones.length} zones` : zones[0].name}`, `${count - ids.length} objet(s) en amont et en aval de ${zones.length > 1 ? `${zones.length} zones` : zones[0].name}`));
  }
}

function zoneSelection() {
  return isZonePanelOpen() ? openedZones() : [];
}

// Hovering a zone on the map previews what a click on it lights. The walk is
// lightZoneLineage's, kept per zone for as long as the flow it was walked on:
// the pointer crosses the same few boxes over and over.
const zoneReach = { adj: null, byZone: new Map() };
view.on("zonehover", (zone) => {
  if (!zone || state.jobView) {
    view.setZonePreview(null);
    return;
  }
  if (zoneReach.adj !== state.adj) {
    zoneReach.adj = state.adj;
    zoneReach.byZone.clear();
  }
  const id = zone.id || "";
  let ids = zoneReach.byZone.get(id);
  if (!ids) {
    ids = walkLineages(zoneMembers(id).map((n) => n.id));
    zoneReach.byZone.set(id, ids);
  }
  view.setZonePreview(zone, ids);
});

view.on("zoneselect", (zone) => selectZones(zone ? [zone.id || ""] : []));
view.on("zonepick", (zone) => {
  const ids = zoneSelection();
  const id = zone.id || "";
  const i = ids.indexOf(id);
  if (i >= 0) ids.splice(i, 1);
  else ids.push(id);
  selectZones(ids);
});
view.on("zonemarquee", (zones) => {
  const ids = zoneSelection();
  for (const z of zones) if (!ids.includes(z.id || "")) ids.push(z.id || "");
  selectZones(ids);
});

initZonePanel({
  palette: () => state.flow?.zonePalette || [],
  members: (id) => zoneMembers(id),
  editable: (id) => !!id && (state.flow?.zones || []).some((z) => z.id === id),
  writable: () => {
    const inst = state.instances.find((i) => i.name === state.instance);
    return inst && !inst.writable
      ? [false, tr(`Instance ${inst.name} is read-only: its zones are changed from the design node.`, `L'instance ${inst.name} est en lecture seule : ses zones se modifient depuis le nœud de design.`)]
      : [true, ""];
  },
  // A name or a colour is drawn on the flow, and a longer name changes the
  // box's width: a reload, and the panel stays on the same zones.
  onSaved: async (res, ids) => {
    if (res.changed) {
      toast(ids.length > 1 ? tr(`${ids.length} zones recoloured`, `${ids.length} zones recolorées`) : tr(`Zone ${res.name} saved`, `Zone ${res.name} enregistrée`));
    }
    const keep = zoneSelection();
    if (state.project) await loadFlow(state.project, { refresh: true });
    selectZones(keep);
  },
  onDeleted: async (names) => {
    if (names) {
      toast(names.length > 1
        ? tr(`${names.length} zones deleted — their objects are in the default zone`, `${names.length} zones supprimées — leurs objets sont dans la zone par défaut`)
        : tr(`Zone ${names[0]} deleted — its objects are in the default zone`, `Zone ${names[0]} supprimée — ses objets sont dans la zone par défaut`));
    }
    closeInspector();
    if (state.project) await loadFlow(state.project, { refresh: true });
  },
  // What the zones hold, as a selection: moving it all elsewhere, building it
  // or deleting it is then the selection panel's work.
  onSelect: (ids) => morph(() => {
    closeZonePanel();
    view.setZoneSelection([]);
    setSelection(ids);
  }),
  onChange: (ids) => morph(() => selectZones(ids)),
});

el.zoneEdit.addEventListener("click", () => {
  const id = view.selected?.zone;
  const zone = (state.flow?.zones || []).find((z) => z.id === id);
  editZone(zone);
});

// focusZone puts the cursor on the zone control rather than opening a copy of it
// somewhere else. The inspector is where the object is already being looked at,
// and there is exactly one place in this window where an object's zone is set.
function focusZone() {
  if (isMultiOpen()) {
    focusMultiZone();
    return;
  }
  if (!view.selected || view.selected.foreign) return;
  closeEditor();
  closeDatasetPanel();
  closeVariablesPanel();
  closeDocsPanel();
  closeComposer();
  closeRemovePanel();
  closeStoragePanel();
  el.inspector.hidden = false;
  el.zoneSelect.scrollIntoView({ block: "nearest" });
  el.zoneSelect.focus();
}

el.zoneSelect.addEventListener("change", () => {
  const value = el.zoneSelect.value;
  if (value === "__new__") {
    el.zoneNewRow.hidden = false;
    el.zoneNew.value = "";
    el.zoneNew.focus();
    return;
  }
  el.zoneNewRow.hidden = true;
  if (value === (view.selected?.zone || "")) return;
  moveToZone({ zone: value });
});

el.zoneCreate.addEventListener("click", () => {
  const name = el.zoneNew.value.trim();
  if (!name) {
    el.zoneNew.focus();
    return;
  }
  moveToZone({ newZone: name });
});
el.zoneNew.addEventListener("keydown", (e) => {
  if (e.key === "Enter") { e.preventDefault(); el.zoneCreate.click(); }
});

// The settings panel and the editor sit in the same place, so one opening closes
// the other. Two stacked panels over the same object would leave it unclear
// which of them the next keystroke belongs to.
function settingsForSelected({ data = false, history = false } = {}) {
  // Several objects: what they have in common to be set is where they live.
  if (isMultiOpen()) {
    storageMulti();
    return;
  }
  const node = view.selected;
  if (!node) {
    toast(tr("Select a dataset.", "Sélectionnez un dataset."));
    return;
  }
  if (node.kind === "recipe") {
    editSelected(node, { settings: true });
    return;
  }
  if (node.kind !== "dataset") {
    toast(tr(`${node.name} has no settings that open here.`, `${node.name} n'a pas de réglages qui s'ouvrent ici.`));
    return;
  }
  morph(() => {
    closeEditor();
    closeComposer();
    el.inspector.hidden = true;
    openDatasetPanel(node, { data, history });
  });
}

// The instance picker. Changing instance changes everything the window is about
// — the projects, the flow, and every answer computed from them — so it goes
// back to the project list rather than carrying a selection across to an
// instance where it may not exist.
el.instance.addEventListener("change", () => switchInstance());

async function switchInstance() {
  state.instance = el.instance.value;
  // Before anything can be opened against the new instance. A panel still
  // holding the old one would write a recipe to the box you just left, and a
  // design/automation pair shares project keys by construction, so the request
  // would succeed.
  setPanelContexts(null);
  // The code index was built from the other instance's recipes, and its hits
  // name projects that may not exist here.
  state.codeSearch = null;
  try {
    await loadProjects();
    state.project = null;
    state.flow = null;
    // What is on screen was about the other instance. The comparison and the
    // durations are the two that would otherwise survive the change and go on
    // answering about a pair of instances that is no longer the one selected.
    clearDiff();
    clearTiming();
    clearChanges();
    closeEditor();
    closeDatasetPanel();
    closeVariablesPanel();
    closeDocsPanel();
    closeComposer();
    closeRemovePanel();
    closeStoragePanel();
    closeInspector();
    view.setData({ nodes: [], edges: [], width: 0, height: 0 });
    document.title = "Legato";
    el.stats.textContent = "";
    renderPill();
    goHome();
  } catch (err) {
    showOverlay(tr("Loading the projects impossible", "Chargement des projets impossible"), err.message, { hint: err.hint, error: true });
  }
}

// The three topbar controls that go with it, and that went the same way: the
// project button opens the palette — which is the project chooser now that it
// mixes projects, objects and commands — and the two on the right do what F and
// R do, for whoever reaches for the button rather than the key.
el.fit.addEventListener("click", () => {
  view.fit();
  tourSignal("fit");
});
el.refresh.addEventListener("click", () => {
  if (state.project) loadFlow(state.project, { refresh: true });
});

el.inspEdit.addEventListener("click", () => editSelected());
el.inspSettings.addEventListener("click", () => settingsForSelected());
el.inspDelete.addEventListener("click", deleteSelected);
el.compare.addEventListener("click", openCompareMenu);
el.timingBtn.addEventListener("click", () => showTimings({ toggle: true }));
el.changesBtn.addEventListener("click", () => showChanges({ toggle: true }));

// The bar's overflow, and the rule that makes it trustworthy: it holds **exactly
// what the bar had to hide**, worked out from what is off screen at the moment
// it opens rather than from a list kept in step by hand — one that would go
// stale the first time a breakpoint moved.
//
// Each entry presses the control it stands for instead of repeating what that
// control does, so the two can never disagree. The shortcuts are spelled out
// because this is also where someone finds out there is one.
const OVERFLOW = [
  [tr("Compare with another instance…", "Comparer à une autre instance…"), "", () => el.compare],
  [tr("Build durations", "Durées de build"), "", () => el.timingBtn],
  [tr("Recent changes", "Changements récents"), "H", () => el.changesBtn],
  [tr("Fit to screen", "Ajuster à l'écran"), "F", () => el.fit],
  [tr("Reload from DSS", "Recharger depuis DSS"), "R", () => el.refresh],
  [tr("Light / dark theme", "Thème clair / sombre"), "T", () => el.theme],
  [tr("Settings", "Réglages"), "Ctrl+,", () => $("settings-btn")],
];

el.more.addEventListener("click", () => {
  const items = OVERFLOW.filter(([, , node]) => node() && !node().offsetParent).map(
    ([label, hint, node]) => ({ label, hint, run: () => node().click() })
  );
  if (!items.length) return;
  const box = el.more.getBoundingClientRect();
  openMenu({
    // The menu pulls itself back inside the window on its own, so this only has
    // to say where it belongs: under the button it came out of.
    x: box.left,
    y: box.bottom + 6,
    items,
    from: el.more,
  });
});

el.theme.addEventListener("click", toggleTheme);

// No stylesheet rule reaches the canvas, so it does not follow a theme change on
// its own: it has to be told to re-read the palette and repaint.
onThemeChange(() => {
  view.refreshColors();
  columns.refreshColors();
});
onWipe((w) => view.setWipe(w));

el.inspClose.addEventListener("click", () => morph(() => view.select(null)));
// While the columns are open the zoom is theirs.
const zoomColumns = (f) => columns.zoomAt(f, view.usableW / 2, view.midY);
$("shortcuts-btn").addEventListener("click", () => toggleShortcuts());

// The tour is a pointer over the window, so it is told what the window does
// rather than asked to find out: see tour.js.
initTour({
  view,
  project: () => state.project,
  instance: () => state.instance,
  isHome: isHomeOpen,
  onFlow: () => !state.colLineage,
});

function beginTour() {
  if (isShortcutsOpen()) closeShortcuts();
  startTour().catch((err) => toast(err.message, true));
}
$("shortcuts-tour").addEventListener("click", beginTour);
el.zoomIn.addEventListener("click", () => (state.colLineage ? zoomColumns(1.25) : view.zoomBy(1.25)));
el.zoomOut.addEventListener("click", () => (state.colLineage ? zoomColumns(0.8) : view.zoomBy(0.8)));

view.on("viewport", (scale) => {
  el.zoomLevel.textContent = Math.round(scale * 100) + "%";
});

// The field in the bar is a door to the palette, and its hint names the key the
// machine actually has: ⌘ where there is one, Ctrl elsewhere.
el.searchBtn.addEventListener("click", () => openPalette());
if (/Mac|iPhone|iPad/.test(navigator.platform)) el.searchKbd.textContent = "⌘K";

// The settings sheet owns the keyboard while it is up, so its own inputs keep
// working and the flow shortcuts cannot fire behind it.
// A new case for column names, saved in the settings: what the shell draws
// itself is redrawn here, the panels and the canvases listen on their own.
document.addEventListener("legato:names", () => {
  renderPill();
  if (view.selected && !el.inspector.hidden) renderColumnList(view.selected);
  if (state.colLineage) renderColumnsLost();
});

const settings = initSettings({
  onSaved: async (saved) => {
    setStartTheme(saved?.theme || "");
    try {
      await afterSettingsSaved();
    } catch (err) {
      toast(err.message, true);
    }
  },
});

// initHome runs before boot() so that boot can show the landing page. The home
// screen knows nothing about loading a flow; it hands back a project key.
// The scenarios: the list under a pill, a scenario open on the right.
initScenarios({
  onOpen: (id) => openScenario(id),
  onLight: (what) => lightScenario(what),
  onCoverage: (coverage) => paintCoverage(coverage),
  onCreate: ({ from, id }) => apiPost("/api/scenario/create", {
    instance: state.instance, project: state.project, from, id, name: id,
  }),
});

initScenario({
  // What a step names, lit on the flow: the bridge between the list and the
  // canvas, and the only reason to read a scenario here rather than in DSS.
  onLight: (what) => lightScenario(what),
  onClosed: () => { if (state.scenarioLit) clearHighlight(); },
  instancesToCompare: comparableInstances,
  openInstanceMenu: openMenu,
  // Who runs this scenario, and what it sets off: read from the project's
  // listing, which is read once and shared with the panel and the palette.
  loadMap: () => loadScenarios().then((res) => res?.map || null),
  openMap: (id) => openScenarioMap(id),
});

// The right-hand slot: draggable, and known to the canvas. The panels float
// over it, so framing something in the middle of the window puts it behind
// whichever panel is open — at the exact moment one went looking for it. The
// width is handed over as a function, read at framing time; see setInsetSource.
initSlot();
initLoading();
wireCaseKeys();
// The flow is read once; this says when others have worked in the project since.
initStale({
  current: () => (state.project && !isHomeOpen() ? { instance: state.instance, project: state.project } : null),
  reload: () => state.project && loadFlow(state.project, { refresh: true }),
});
view.setInsetSource(slotWidth);
// The dock at the bottom left stops at the panel's edge instead of running under
// it: a long name in the lens used to be cut by the editor, with `Isoler` behind.
{
  const dock = document.querySelector(".canvas-dock");
  watchSlot((covered) => dock.style.setProperty("--dock-r", `${covered}px`));
}
// The console covers the bottom the way the panels cover the right, and is
// handed over the same way: read when framing, not pushed when it opens.
view.setInsetBottomSource(consoleInset);
initConsole({
  openSettings: () => settings.open(),
  // The menu primitive, for the cells and headers of a result.
  openMenu,
});

// Nothing on the right closes on a click on the canvas. The inspector follows
// the selection, and the panels that were opened to work in — the editor, a
// dataset's settings, the variables, the documentation, a build's detail — stay
// until their cross, Escape or another panel takes the seat: the flow is where
// one looks for the next thing to compare or to point at, and a click there is
// part of using them. The editor flushes what it has not saved before closing,
// so nothing is lost.

const home = initHome({
  onOpen: (projectKey) => loadFlow(projectKey),
  // The landing page can be reached straight from its own brand button, which
  // never goes through goHome() — so the project label has to clear here too,
  // or it would go on naming a project the canvas behind it no longer shows.
  onShow: () => {
    el.projectLabel.hidden = true;
    arrive({ home: true });
    tourSignal("home");
  },
});


// ---- places ----
//
// Back and forward are the browser's own (places.js); this says where a place is
// and how the window gets to one. A selection is a place, so is a project and
// so is the landing page. Anything else on screen — a panel, the lineage — is a
// view of the object and not part of where one is.

view.on("select", (node) => {
  // The foreign proxies of another project and a cut of the flow are not places
  // a bare address could name.
  if (!node || node.foreign || !state.project || state.isolated) return;
  arrive({ instance: state.instance, project: state.project, node: node.id });
});

async function restorePlace(place) {
  if (place.home) {
    if (!isHomeOpen()) goHome();
    return;
  }
  if (place.instance && place.instance !== state.instance &&
      state.instances.some((i) => i.name === place.instance && i.hasKey)) {
    el.instance.value = place.instance;
    await switchInstance();
  }
  const loaded = state.project === place.project && state.flow && !state.isolated;
  if (!loaded) {
    await openProjectFlow(place.project, place.node);
    return;
  }
  home.hide();
  if (place.node && state.nodeById.has(place.node)) {
    view.select(place.node);
    view.centerOn(place.node);
  } else if (!place.node) {
    view.select(null);
  }
}

initPlaces({ restore: restorePlace });

// linkTo is what `legato flow` opens on the object: the instance only when it is
// not the one a bare `legato flow` would use.
function linkTo(node) {
  const instance = state.instance && state.instance !== state.defaultInstance ? ` -instance ${state.instance}` : "";
  return `legato flow${instance} ${state.project}/${node.id}`;
}

// The panels that take the right-hand seat for working in. Escape pressed in
// one of their fields is for the layers, not for the field.
const WORKING_PANELS = "#editor, #reference, #dsettings, #variables, #compose, #remove, #storage";
const WALK_KEYS = { ArrowLeft: 1, ArrowRight: 1, ArrowUp: 1, ArrowDown: 1 };

// Declared in the order they used to close; see layers.js for what that now means.
defineLayers([
  { isOpen: isMenuOpen, close: () => closeMenu() },
  { isOpen: () => !el.jobsPanel.hidden, close: () => setJobsPanel(false) },
  // Before the editor: opened in the same instant, the result goes first.
  { isOpen: isEditorResultOpen, close: closeEditorResult },
  { isOpen: isEditorOpen, close: () => morph(() => closeEditor({ cancellable: true })) },
  { isOpen: isReferenceOpen, close: closeReference },
  { isOpen: isVariablesOpen, close: () => morph(dismissVariablesPanel) },
  { isOpen: isDocsOpen, close: () => morph(dismissDocsPanel) },
  {
    isOpen: isDatasetPanelOpen,
    close: () => morph(() => {
      closeDatasetPanel();
      closeVariablesPanel();
      closeDocsPanel();
      returnToInspector();
    }),
  },
  // Backing out of a pending deletion has to be the easiest thing in the room.
  {
    isOpen: isRemoveOpen,
    close: () => morph(() => {
      closeRemovePanel();
      view.setDoomed(null);
      returnToInspector();
    }),
  },
  {
    isOpen: isStorageOpen,
    close: () => morph(() => {
      closeStoragePanel();
      returnToInspector();
    }),
  },
  // Closing the composer takes the ghost off the flow with it.
  {
    isOpen: isComposerOpen,
    close: () => morph(() => {
      closeComposer();
      view.setGhosts(null);
      returnToInspector();
    }),
  },
  { isOpen: isDiffPanelOpen, close: closeDiffPanel },
  { isOpen: isChangesPanelOpen, close: closeChangesPanel },
  { isOpen: isTimingPanelOpen, close: closeTimingPanel },
  { isOpen: isDiffOn, close: clearDiff },
  { isOpen: isChangesOn, close: clearChanges },
  { isOpen: isTimingOn, close: clearTiming },
  { isOpen: () => !el.jobPanel.hidden, close: closeJobPanel },
  { isOpen: isScenariosPanelOpen, close: closeScenariosPanel },
  { isOpen: isScenarioOpen, close: () => morph(closeScenario) },
  { isOpen: isCoveragePainted, close: clearCoverage },
  { isOpen: () => !colEl.panel.hidden, close: closeColumnsLost },
  { isOpen: () => !!state.colLineage, close: leaveColumns },
  { isOpen: () => !!state.isolated, close: leaveIsolation },
  { isOpen: isZonePanelOpen, close: () => morph(closeInspector) },
  {
    isOpen: () => !!view.pickedZone,
    close: () => {
      view.pickedZone = null;
      view.schedule();
    },
  },
  { isOpen: isMultiOpen, close: () => morph(() => setSelection([])) },
  {
    // Not the lineage: it is the selection's, and Escape ends it by ending that.
    isOpen: () => !!(state.filter || state.columnSearch),
    close: clearHighlight,
  },
  // The selection, not the box: a working panel hides the inspector while it
  // holds the seat, and the inspector coming back must not count as opened last.
  { isOpen: () => !el.inspector.hidden || !!view.selected, close: () => morph(() => view.select(null)) },
  // Declared before the console: opened in the same instant, the result goes first.
  { isOpen: isConsoleResultOpen, close: closeConsoleResult },
  { isOpen: isConsoleOpen, close: toggleConsole },
]);

document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === ",") {
    e.preventDefault();
    if (!isSettingsOpen()) settings.open();
    return;
  }
  // Read from the character, with the physical key as a fallback: "?" is
  // Maj+, on an AZERTY keyboard and Maj+/ on a QWERTY one. Ahead of the typing
  // guard, since the text area of the editor is where this is wanted most.
  if ((e.ctrlKey || e.metaKey) && (e.key === "?" || (e.shiftKey && e.code === "Slash"))) {
    e.preventDefault();
    toggleShortcuts();
    return;
  }
  if (isSettingsOpen() || isShortcutsOpen() || isLeaving()) return;

  // The console is written in while looking at the flow, and closed by what
  // opened it: an Escape pressed in it is not for the panels beside it, which
  // would close under the hand that was only leaving a text field. Ctrl+J is
  // its switch, before the typing guard — it is wanted most from the field.
  if (e.key === "Escape" && e.target instanceof Element && e.target.closest("#console")) return;
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "j" && !isHomeOpen()) {
    e.preventDefault();
    toggleConsole();
    return;
  }

  // The palette floats over every panel, so its Escape is the topmost one: it
  // must not fall through to the editor or panel underneath and close that too.
  if (isPaletteOpen() && e.key === "Escape") {
    e.preventDefault();
    closePalette();
    return;
  }
  // Escape closes what was opened last (layers.js). It is read ahead of the
  // typing guard below because the text areas of the working panels are where
  // it is wanted most; a field anywhere else keeps its Escape for itself.
  if (e.key === "Escape") {
    const typed = e.target instanceof HTMLInputElement ||
      e.target instanceof HTMLSelectElement ||
      e.target instanceof HTMLTextAreaElement;
    if (isHomeOpen() || (typed && !e.target.closest(WORKING_PANELS))) return;
    // Held down, the key would run through every layer and out of the project;
    // the landing page is one deliberate press away, not a repeat.
    if (closeTopLayer()) e.preventDefault();
    else if (!e.repeat) goHome();
    return;
  }

  // A text area is somewhere you type: without it here, writing "refresh" in a
  // Python recipe would reload the flow six times.
  const typing = e.target instanceof HTMLInputElement ||
    e.target instanceof HTMLSelectElement ||
    e.target instanceof HTMLTextAreaElement;

  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    togglePalette();
    return;
  }
  // The landing page has its own search field and its own arrow-key handling, so
  // the flow shortcuts stay out of its way — Ctrl+K above is the one exception,
  // since the palette is useful from anywhere.
  if (isHomeOpen()) return;
  if (typing) return;

  // Building, by keyboard. Read from e.code rather than e.key because Alt+B on a
  // Mac types ∫ — the physical key is the shortcut, not the character it makes.
  //
  //   B        this object and nothing else
  //   Maj+B    what has changed upstream, then this object
  //   Alt+B    everything upstream, rebuilt whether it needs it or not
  //
  // The bare key is the narrowest build, and the modifiers widen it: one more
  // key, one more amount of compute. The widest one arms rather than firing,
  // exactly as its button does — it can run for hours on a real project, and a
  // keystroke is not a decision anyone made on purpose. A second Alt+B launches it.
  // Deleting. Both keys, because they are the same key: the one at the top right
  // of a Mac keyboard is labelled delete and reports Backspace, and a shortcut
  // that only answered to the other one would be a shortcut that does not exist
  // on half the machines this runs on. Neither fires anything by itself — they
  // open the panel, where the button then has to be armed.
  if ((e.key === "Delete" || e.key === "Backspace") && !e.ctrlKey && !e.metaKey && !e.altKey) {
    e.preventDefault();
    deleteSelected();
    return;
  }

  // Creating. N is the step that follows what is selected — a recipe reading it
  // — and Maj+N is the other kind of creation, a table this project does not
  // compute. Read from e.code for the same reason the build keys are: the
  // physical key is the shortcut.
  if (e.code === "KeyN" && !e.ctrlKey && !e.metaKey && !e.altKey) {
    e.preventDefault();
    compose(e.shiftKey ? "dataset" : "recipe");
    return;
  }
  if (e.code === "KeyB" && !e.ctrlKey && !e.metaKey) {
    e.preventDefault();
    if (e.altKey) forcedBuildSelected();
    else buildSelected(e.shiftKey ? "RECURSIVE_BUILD" : "NON_RECURSIVE_FORCED_BUILD");
    return;
  }

  // Maj+L is L's finer sibling: the lineage of the columns rather than of the
  // object. Read from the character, as Maj+Q is.
  if (e.key === "L" && e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
    e.preventDefault();
    if (state.colLineage) leaveColumns();
    else openColumns();
    return;
  }
  // The flow is under the columns and out of sight: its keys would act on a
  // picture no one is looking at. F frames what is on screen instead.
  if (state.colLineage && !e.ctrlKey && !e.metaKey && !e.altKey) {
    if (e.key === "f" || e.key === "F") {
      columns.fit();
      return;
    }
    if (e.key in WALK_KEYS || "cClLiIeEsSdDbBnN".includes(e.key)) return;
  }

  // Walking the flow (FlowView.walk). Not from a panel being worked in, nor
  // from anything that already took the key — a table's row cursor, a list
  // that scrolls — and not over a selection of several, which an arrow would
  // silently drop for one of them.
  if (e.key in WALK_KEYS && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
    if (e.defaultPrevented || !state.project || view.multi.size) return;
    if (e.target instanceof Element && e.target.closest(`${WORKING_PANELS}, #console, .sheet, [role=dialog]`)) return;
    e.preventDefault();
    view.walk(e.key);
    return;
  }

  // Maj+Q is Q's narrower sibling: the console, already filled with the
  // selected table. Anything it cannot name falls back to the plain toggle.
  // Read from the character, not e.code: on AZERTY the Q key is KeyA.
  if (e.key === "Q" && e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
    const node = view.selected;
    if (node && node.kind === "dataset" && !node.foreign && node.subType === "Snowflake") {
      e.preventDefault();
      queryTable(node.name);
      return;
    }
  }

  switch (e.key) {
    // The same door as Ctrl+K, for the hand that reaches for the key the old
    // filter field answered to.
    case "/":
      e.preventDefault();
      openPalette();
      break;
    case "f": case "F":
      view.fit();
      tourSignal("fit");
      break;
    case "c": case "C":
      focusNode(view.selected);
      break;
    case "r": case "R":
      if (state.project) loadFlow(state.project, { refresh: true });
      break;
    case "a": case "A":
      if (state.project) openScenariosPanel();
      break;
    case "t": case "T":
      toggleTheme();
      break;
    case "l": case "L":
      if (view.selected) showLineage();
      break;
    case "e": case "E":
      if (e.shiftKey) openBeside();
      else editSelected();
      break;
    case "F2":
      renameSelected();
      break;
    case "s": case "S":
      settingsForSelected();
      break;
    case "h": case "H":
      showChanges({ toggle: true });
      break;
    case "d": case "D":
      settingsForSelected({ data: true });
      break;
    case "v": case "V":
      openProjectVariables();
      break;
    case "q": case "Q":
      // The console focuses its field on opening; without this the keypress
      // that follows this keydown lands in it and types the letter.
      e.preventDefault();
      toggleConsole();
      break;
    case "i": case "I":
      if (state.isolated) leaveIsolation();
      else enterIsolation();
      break;
  }
});

// `legato flow` passes the opening screen in the URL fragment: #settings when it
// starts without a usable configuration, so the first run lands on the form
// instead of on an empty flow view, and #project=KEY when a project was named on
// the command line.
const start = parseStartFragment(location.hash);
if (start.settings) settings.open();

function parseStartFragment(hash) {
  if (hash === "#settings") return { settings: true, project: "", node: "", instance: "" };
  try {
    const place = placeOf(hash);
    if (place) return { settings: false, ...place };
  } catch {
    // A malformed escape is not worth failing the whole start over; the
    // landing page is the right place to land when we cannot tell what was
    // asked for.
  }
  return { settings: false, project: "", node: "", instance: "" };
}

// Before the theme, which tells the native window its colours once it listens.
// The recipe editor settles its own unsaved code before the window goes, with
// the same sheet as when the panel is left.
initWindow({
  notify: toast,
  guards: [async () => {
    await closeEditor({ cancellable: true });
    return !isEditorOpen();
  }],
});

// The theme is already on screen — index.html stamps it before the first paint.
// initTheme hands it to the two places a stylesheet rule cannot reach: the
// window's frame, and the canvas.
initTheme();

boot({ project: start.project, object: start.node, instance: start.instance });
