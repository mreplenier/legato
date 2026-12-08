<div align="center">

<img src="packaging/icon.svg" width="112" height="112" alt="">

# legato

**Seamless data flows, backed by Git.**

Explore, search, edit and build your data flows in a native window, every
change versioned. One binary, smooth even on flows with thousands of objects.

![Rust](https://img.shields.io/badge/Rust-2024-dea584?logo=rust&logoColor=white)
![egui + wgpu](https://img.shields.io/badge/UI-egui%20%2B%20wgpu-5b4fdb)
![Platforms](https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-native-2f855a)

![The column lineage of contrats_enrichis: each card grows into its table, the links arrive layer by layer, then a copied column and an aggregate are hovered](docs/columns.gif)

*Where does this column come from? Press `Shift`+`L` and watch.*

</div>

---

## Why

In a web interface, the everyday questions take many clicks and many pages:

> *Where does this column come from? Who changed this recipe? What will this
> build rebuild? Is prod the same as dev?*

legato answers them in one window.

- **Fast on big projects.** The flow is laid out in Rust and drawn on the GPU.
- **Reads and writes.** Edit recipes, create datasets, move objects between
  zones, run builds and scenarios.
- **Honest.** When the server sends incomplete data, legato tells you where it stopped
  reading, rather than showing an empty panel you would take for "nothing there".
- **Safe saves.** Fields legato does not know about are sent back to the
  server untouched.

## A quick tour

### The whole project on one map

Zoom out to see every zone, zoom in until each one opens. Click a dataset to
light what feeds it and what it feeds, then keep only that path.

![The SINISTRES demo project: the map zoomed into until its zones open, a dataset's lineage lit in waves, then isolated](docs/flow.gif)

### Find anything in a keystroke

`Ctrl`+`K` finds any dataset, recipe, column or scenario and flies you to it.
Start with `$` to search the code of every recipe on the instance.

![The command palette: a dataset found and flown to, then COUNT(DISTINCT searched in the code](docs/palette.gif)

### An editor that knows your project

Completion offers the columns of the tables you read and the project's
variables, a linter checks as you type, a formatter tidies on demand. Then
compare what you wrote with the same recipe in prod, before saving anything.

![The compute_contrats_enrichis recipe edited: a column, then a project variable completed, then the recipe compared with prod's](docs/editor.gif)

### Snowflake, straight from the flow

`Shift`+`Q` on a dataset opens the SQL console on its table; `Ctrl`+`Enter`
runs it on Snowflake with your own token, each column profiled at a glance.

![The SQL console opened on contrats_enrichis's Snowflake table and run, its columns profiled](docs/console.gif)

### Light or dark

![The theme switched to dark and back, the wipe spreading from its button](docs/theme.gif)

### And also

- 🔍 **Compare whole projects**: the flow painted by what differs between two
  instances (dev ↔ prod), down to its scenarios.
- 🕒 **History**: who changed what over the last day, week or month, build
  times on the flow, and a badge when a colleague edits the project you are
  looking at.

## Getting started

### Install

Build it with a recent stable Rust toolchain — no Node, no bundler, no web runtime:

```sh
cargo build --release        # target/release/legato
./build.sh                   # macOS, Windows, Linux (x86_64 + arm64) into dist/
```

On macOS `build.sh` also produces a signed, double-clickable `.app`
([`packaging/macos-signing.md`](packaging/macos-signing.md)); on Linux the
tarball ships `install-linux.sh`, which installs the binary, icon and launcher
entry under `~/.local`.

### First launch

```sh
legato                      # open the window
legato native SINISTRES     # open straight on a project (or PROJECT/object)
```

legato works today with Dataiku DSS instances (design and automation),
through their public API.

The first launch opens **Settings**:

1. Add your instances: a short name, the base URL, and the `design` or
   `automation` role.
2. Paste one **API key per instance**. A personal key is best: legato then has
   your rights, and the server's logs show your name. Keys are kept outside
   `config.json` (encrypted with DPAPI on Windows).
3. Click `Test` to check them.

The interface is in English, or in French if you choose it in the settings.

A two-minute **guided tour** then shows you the flow, the lineage, the columns,
the code and the palette on one of your projects.

### Command line

| Command | |
|---|---|
| `legato instances` | Configured instances and the state of their keys |
| `legato projects` | Projects visible with the current key |
| `legato check` | Check API access and rights |
| `legato serve` | Local HTTP server only (used for testing) |

Environment variables override everything: `LEGATO_<INSTANCE>_API_KEY`,
`LEGATO_GITLAB_TOKEN`, `LEGATO_CONFIG_DIR`.

## Roadmap

legato began as a faster window onto an existing data platform. Where it is
heading: the same flow, lineage and editor, running on **your own git
repository and your own warehouse**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/roadmap-dark.svg">
  <img alt="Roadmap: Go + WebView (done, Sep → Nov 2026), native Rust (now, since Nov 2026), a proof of concept on a git repository and DuckDB (next), an open stack (later)" src="docs/roadmap-light.svg">
</picture>

**✅ Where it comes from — Go + web** · *Sep → Nov 2026*\
A Go server and a JavaScript front end in a WebView, with DSS as the only
source. Frozen at the local `go` tag, and still the oracle the port is checked
against.

**🔵 Where it is — fully native Rust** · *since Nov 2026*\
One binary, painted on the GPU, the native window by default. Still to do: a
few screens (recipe history, renaming), the Windows packaging, the Go tests
still to port.

**○ Next — a proof of concept: the app, a repository and DuckDB**
- **The project in git**: recipes and settings as plain files in a
  repository, versioned and reviewed like code.
- **Run locally on DuckDB**: build and query the data with no server.
- **Flow and column lineage read from the code**, in the same window.

**○ Later — an open stack**
- **dbt**: open a dbt project as a flow — models as recipes, linked by their
  `ref()`, column lineage from the compiled SQL.
- **Other warehouses**: Snowflake and others, beside DuckDB.

Progress, decisions and known gaps are tracked in
[`PLAN-MIGRATION.md`](PLAN-MIGRATION.md).

## Under the hood

legato is a **fully native Rust application**: no web stack, tighter control
over memory and rendering.

```
├── src/
│   ├── bin/legato/     the command line and the window's entry point
│   ├── dss/            DSS API client and pure logic: flow, SQL, column tracing, diffs…
│   ├── layout/         flow layout: layered graph, zones, colour lanes, column tables
│   ├── app/            native UI (egui on wgpu): canvas, panels, code editor, motion
│   ├── doc/            project documentation: pictures of the flow, HTML and Markdown
│   ├── ui/             local HTTP server, kept as the reference for the port
│   ├── model.rs        flow objects, independent of the REST payloads
│   ├── config.rs       instances and settings; secret.rs keeps the API keys
│   └── snowflake.rs    the SQL console's Snowflake client
├── testdata/golden/    outputs recorded from the Go client
├── tools/compare/      pixel comparison with the web page, the README's GIFs
├── packaging/          icons, macOS signing, Linux installer
├── vendor/             the patched egui-wgpu
└── build.sh            release builds for every platform into dist/
```

<details>
<summary><b>Engineering choices</b></summary>

- **Toolkit chosen by measurement.** egui and iced were prototyped on the same
  real flow and on synthetic flows of up to 9,344 nodes. egui won on frame
  rate, peak memory (105 MB vs 139 MB) and binary size (18.6 MB vs 26.2 MB), and
  on code that reads without knowing the framework.
- **In-process, no serialisation.** The UI calls the DSS client and the layout
  engine directly on tokio tasks; there is no HTTP or JSON between computing
  and painting.
- **A code editor painted from scratch** on egui's `Painter`, because no
  existing Rust text widget supports multiple cursors.
- **GPU effects.** Frosted-glass surfaces and morph blurs are two-pass Gaussian
  blurs in wgpu, cached between frames when what they cover hasn't changed.
- **Frame pacing.** A one-line patch to `egui-wgpu` ([`vendor/`](vendor/README.md))
  stopped Wayland from dropping 5–10 % of frames: 35–50 fps → 57–60 fps on
  the same scenario.

</details>

<details>
<summary><b>How the port is verified</b></summary>

A rewrite is only useful if nothing regresses. Three safety nets:

1. **Golden files** recorded from the Go implementation for the pure logic
   (`testdata/golden`).
2. **JSON diffing** of the Go and Rust servers on the same synthetic DSS:
   1,900+ reads and 55 replayed writes, identical outputs.
3. **Pixel comparison** of every native screen against the web page it
   replaces, at rest and frame by frame through animations, with a fixed clock
   ([`tools/compare`](tools/compare/README.md)). Remaining differences are
   written down, never hidden.

</details>

## License

© 2026 Mathieu Eplenier. All rights reserved — see [LICENSE](LICENSE).
Not affiliated with Dataiku. Screenshots show a synthetic demo instance.
