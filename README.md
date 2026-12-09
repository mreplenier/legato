<div align="center">

<h1><img src="docs/logo.svg" width="90" height="98" alt=""><br>legato</h1>

**Seamless data flows, backed by Git.**

Explore, search, edit and build your data flows in a native window,<br>
every change versioned. One binary, smooth even on flows with thousands of objects.

![Rust](https://img.shields.io/badge/Rust-dea584?logo=rust&logoColor=white)
![Platforms](https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-native-2f855a)
![Status](https://img.shields.io/badge/status-in%20development-5c49c9)
[![Last commit](https://img.shields.io/github/last-commit/mreplenier/legato?color=2563c9)](https://github.com/mreplenier/legato/commits/main)
[![License](https://img.shields.io/badge/license-all%20rights%20reserved-6b7078)](LICENSE)

[**Tour**](#a-quick-tour) · [**Get started**](#getting-started) · [**Keys**](#keys-worth-knowing) · [**Roadmap**](#roadmap) · [**Under the hood**](#under-the-hood)

<br>

![The column lineage of contrats_enrichis: each card grows into its table, the links arrive layer by layer, then a copied column and an aggregate are hovered](docs/columns.gif)

*Where does this column come from? Press <kbd>Shift</kbd> <kbd>L</kbd> and watch.*

</div>

<br>

## Why

In a web interface, the everyday questions take many clicks and many pages:

> *Where does this column come from? Who changed this recipe?*<br>
> *What will this build rebuild? Is prod the same as dev?*

legato answers them in one window.

<table>
<tr>
<td width="50%" valign="top">

**⚡ Fast on big projects**<br>
The flow is laid out in Rust and drawn on the GPU.

</td>
<td width="50%" valign="top">

**✏️ Reads and writes**<br>
Edit recipes, create datasets, move objects between zones, run builds and
scenarios.

</td>
</tr>
<tr>
<td width="50%" valign="top">

**🧭 Honest**<br>
When the server sends incomplete data, legato tells you where it stopped
reading, rather than showing an empty panel you would take for "nothing there".

</td>
<td width="50%" valign="top">

**🛟 Safe saves**<br>
Fields legato does not know about are sent back to the server untouched.

</td>
</tr>
</table>

## A quick tour

### 🗺️ The whole project on one map

Zoom out to see every zone, zoom in until each one opens. Click a dataset to
light what feeds it and what it feeds, then keep only that path.

![The SINISTRES demo project: the map zoomed into until its zones open, a dataset's lineage lit in waves, then isolated](docs/flow.gif)

### ⌨️ Find anything in a keystroke

<kbd>Ctrl</kbd> <kbd>K</kbd> finds any dataset, recipe, column or scenario and
flies you to it. Start with <kbd>$</kbd> to search the code of every recipe on
the instance.

![The command palette: a dataset found and flown to, then COUNT(DISTINCT searched in the code](docs/palette.gif)

### 📝 An editor that knows your project

Completion offers the columns of the tables you read and the project's
variables, a linter checks as you type, a formatter tidies on demand. Then
compare what you wrote with the same recipe in prod, before saving anything.

![The compute_contrats_enrichis recipe edited: a column, then a project variable completed, then the recipe compared with prod's](docs/editor.gif)

### ❄️ Snowflake, straight from the flow

<kbd>Shift</kbd> <kbd>Q</kbd> on a dataset opens the SQL console on its table;
<kbd>Ctrl</kbd> <kbd>Enter</kbd> runs it on Snowflake with your own token, each
column profiled at a glance.

![The SQL console opened on contrats_enrichis's Snowflake table and run, its columns profiled](docs/console.gif)

### 🌗 Light or dark

<kbd>T</kbd> switches the theme, from anywhere on the flow.

![The theme switched to dark and back, the wipe spreading from its button](docs/theme.gif)

### And also

- 🔍 **Compare whole projects**: the flow painted by what differs between two
  instances (dev ↔ prod), down to its scenarios.
- 🕒 **History**: who changed what over the last day, week or month, build
  times on the flow, and a badge when a colleague edits the project you are
  looking at.
- 🏗️ **Builds from the flow**: <kbd>B</kbd> builds the selected object,
  <kbd>Shift</kbd> <kbd>B</kbd> whatever is missing upstream.

## Getting started

### Install

Build it with a recent stable Rust toolchain — no Node, no bundler, no web
runtime:

```sh
cargo build --release        # target/release/legato
./build.sh                   # macOS, Windows, Linux (x86_64 + arm64) into dist/
```

- **macOS**: `build.sh` also produces a signed, double-clickable `.app`
  ([`packaging/macos-signing.md`](packaging/macos-signing.md)).
- **Linux**: the tarball ships `install-linux.sh`, which installs the binary,
  icon and launcher entry under `~/.local`.

### First launch

```sh
legato                      # open the window
legato native SINISTRES     # open straight on a project (or PROJECT/object)
```

legato works today with Dataiku DSS instances (design and automation), through
their public API. The first launch opens **Settings**:

1. **Add your instances**: a short name, the base URL, and the `design` or
   `automation` role.
2. **Paste one API key per instance.** A personal key is best: legato then has
   your rights, and the server's logs show your name. Keys are kept outside
   `config.json` (encrypted with DPAPI on Windows).
3. **Click `Test`** to check them.

A two-minute **guided tour** then shows you the flow, the lineage, the columns,
the code and the palette on one of your projects. The interface is in English,
or in French if you choose it in the settings.

### Command line

| Command | What it does |
|---|---|
| `legato instances` | Configured instances and the state of their keys |
| `legato projects` | Projects visible with the current key |
| `legato check` | Check API access and rights |
| `legato serve` | Local HTTP server only (used for testing) |

Environment variables override everything: `LEGATO_<INSTANCE>_API_KEY`,
`LEGATO_GITLAB_TOKEN`, `LEGATO_CONFIG_DIR`.

## Keys worth knowing

| Keys | What they do |
|---|---|
| <kbd>Ctrl</kbd> <kbd>K</kbd> or <kbd>/</kbd> | Search everything, run any command |
| <kbd>F</kbd> | Fit the flow to the screen |
| <kbd>L</kbd> · <kbd>I</kbd> | Frame the object's lineage · isolate it |
| <kbd>Shift</kbd> <kbd>L</kbd> | Column lineage of the selected dataset |
| <kbd>E</kbd> | Edit the recipe's code |
| <kbd>Q</kbd> · <kbd>Shift</kbd> <kbd>Q</kbd> | SQL console · on the dataset's Snowflake table |
| <kbd>B</kbd> · <kbd>Shift</kbd> <kbd>B</kbd> | Build this object · what is missing upstream |
| <kbd>H</kbd> | Recent changes |
| <kbd>Alt</kbd> <kbd>←</kbd> · <kbd>Alt</kbd> <kbd>→</kbd> | Back · forward to the previous place |
| <kbd>Esc</kbd> | Close the last panel opened |

<kbd>Ctrl</kbd> is <kbd>⌘</kbd> on macOS. <kbd>Ctrl</kbd> <kbd>Shift</kbd>
<kbd>?</kbd> lists every shortcut in the app.

## Roadmap

Today legato runs **on top of DSS**, a faster window onto an existing instance.
Next it runs **on top of dbt**; later it stands **on its own**, with your SQL
and Python scripts in a git repository, run on any warehouse. The same flow,
lineage and editor in all three.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/roadmap-dark.svg">
  <img alt="Roadmap: legato on top of DSS today (now), on top of dbt next, on its own later (SQL and Python scripts in git, run on DuckDB, Snowflake or another warehouse); all three through one shared core into one window, the Rust version in development since Nov 2026, after a Go + WebView prototype (Sep → Nov 2026)" src="docs/roadmap-light.svg">
</picture>

<table>
<tr>
<td width="50%" valign="top">

**✅ Done — the Go + WebView prototype**<br>
<sub>Sep → Nov 2026</sub>

A Go server and a JavaScript front end in a WebView, with DSS as the only
source. Frozen at the local `go` tag, and still the oracle the port is checked
against.

</td>
<td width="50%" valign="top">

**🟣 Now — the Rust version, on top of DSS**<br>
<sub>in development since Nov 2026</sub>

A single native binary; every screen of the prototype now lives in it. Still
to do: the dark-theme films, the window's finish on Windows and macOS, and the
rest of the Go tests.

</td>
</tr>
<tr>
<td width="50%" valign="top">

**🔵 Next — on top of dbt**<br>
<sub>the second source</sub>

- **One core for every version**: the flow, its lineage and the SQL tools
  move out of the DSS client.
- **A dbt project opened as a flow**, models linked by their `ref()`.
- **Column lineage from the compiled SQL**; dbt still runs the models.

</td>
<td width="50%" valign="top">

**⚪ Later — on its own**<br>
<sub>after dbt</sub>

- **The project in git**: SQL and Python scripts, versioned and reviewed like
  code.
- **Run on any warehouse**: DuckDB first, locally with no server, then
  Snowflake and others.
- **Flow and column lineage read from the code**, in the same window.
- **From DSS to git**: the SQL and Python recipes of a DSS project written out
  as scripts in a repository.

</td>
</tr>
</table>

## Under the hood

legato is a **fully native Rust application**: no web stack, tighter control
over memory and rendering.

```
legato/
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

<br>

- **Toolkit chosen by measurement.** egui and iced were prototyped on the same
  real flow and on synthetic flows of up to 9,344 nodes. egui won on frame
  rate, peak memory (105 MB vs 139 MB) and binary size (18.6 MB vs 26.2 MB),
  and on code that reads without knowing the framework.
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

<br>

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

---

<div align="center">
<sub>
© 2026 Mathieu Eplenier. All rights reserved — see <a href="LICENSE">LICENSE</a>.<br>
Not affiliated with Dataiku. Screenshots show a synthetic demo instance.
</sub>
</div>
