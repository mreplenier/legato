# Working on this repository

legato (`legato`; called `dku` until December 2026) is a replacement client for
the Dataiku DSS web interface, ported from the Go client (frozen at this
repository's local `go` tag, where it is still `dku`; the port lives on
`main`). The product never names Dataiku: its name, window, docs and pitch say
legato, and DSS appears only where the app says what the server does or
where it opens it (« Open in DSS »).

The goal is a **fully native Rust** app: better control of memory, more
performance, above all on the front end. It is not a mere rewrite: every port
is a chance to optimise with what Rust allows.

## Minimal code

- As little code as possible, readable at a glance.
- No incomprehensible boilerplate: no opaque home-made macros, no layers of
  abstraction or generics without a real need, no trait with a single
  implementation.
- A module must be understandable without knowing the framework around it.
- Write like the neighbouring code: same density of comments, same names,
  same idioms.
- Avoid needless copies (`&str`, `Cow`, `Arc`) and intermediate allocations,
  but measure before optimising.

## Porting rules

- Round-trip writes: never lose a field the code does not know.
- « Never guess »: if a piece of DSS data is missing or ambiguous, say so
  rather than invent.
- Code, comments and docs in English. The interface is in English by default
  and in French when the settings say so (`language: "fr"`): every text
  carries both, `tr("Delete", "Supprimer")` (`src/i18n.rs`, `i18n.js` for the
  web page). Tests run in French, the language the golden files were recorded
  in.
- The interface says « script » (« un script », masculine) for what DSS calls
  a recipe, in both languages; the code, the API and DSS's own messages keep
  `recipe`. The golden files keep Go's word: `golden()` in
  `src/dss/golden.rs` maps it on reading.
- Commits on `main`, the only branch, messages prefixed `feat:` / `fix:`; the
  Go stays readable at the `go` tag.
- Pure logic checked by golden files (`testdata/golden`, recorded from Go);
  HTTP server checked by a Go/Rust JSON diff on the demo DSS.
- rustfmt and clippy are not installed.

## Front end

Native only, no web (neither WebView nor embedded HTML/JS) in the end.
Toolkit: egui/eframe (wgpu), chosen on prototypes against iced (reasons and
measures in the plan). The interface calls `dss`/`layout` in process, with no
HTTP nor JSON between computing and rendering; the code editor is a home-made
widget on the `Painter`. The migration plan is in `PLAN-MIGRATION.md`: what is
done, what is left, the next step.

- No visual regression: a native screen is only done once its capture has
  been compared with the page's on the demo (`tools/compare/README.md`).
  Sizes and colours come from `src/ui/assets` (app.css, *.js), never
  invented; a remaining gap is said and noted in the plan.
- Animations are ported too: app.css's `transition`/`animation` on the
  screen's selectors, motion.js's morphs (`--dur` 130 ms, `--dur-morph`
  420 ms); shared helpers in `src/app/kit.rs`.
