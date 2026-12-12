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
  carries both, `tr("Delete", "Supprimer")` (`src/i18n.rs`). Tests run in French, the language the golden files were recorded
  in.
- The interface says « script » (« un script », masculine) for what DSS calls
  a recipe, in both languages; the code, the API and DSS's own messages keep
  `recipe`. The golden files keep Go's word: `golden()` in
  `src/dss/golden.rs` maps it on reading.
- GitHub flow since 2026-12-12: each change on its own branch from `main`,
  merged through a pull request; messages prefixed `feat:` / `fix:`. The Go
  stays readable at the `go` tag.
- Pure logic checked by golden files (`testdata/golden`, recorded from Go);
  the server's methods tested in process against a fake DSS.
- rustfmt and clippy are not installed.

## Front end

Native only: no WebView, no embedded HTML/JS, no local HTTP server.
Toolkit: egui/eframe (wgpu), chosen on prototypes against iced (reasons and
measures in the plan). The interface calls `dss`/`layout` in process, with no
HTTP nor JSON between computing and rendering; the code editor is a home-made
widget on the `Painter`. The migration plan is in `PLAN-MIGRATION.md`: what is
done, what is left, the next step.

- No visual regression: a screen that changes is captured on the demo before
  and after (`tools/compare/README.md`). Sizes and colours come from the
  theme (`src/app/theme.rs`) and the neighbouring screens, never invented; a
  remaining gap is said and noted in the plan.
- Motion follows the same durations everywhere (`DUR` 130 ms, `DUR_MORPH`
  420 ms) through the shared helpers of `src/app/kit.rs`.
