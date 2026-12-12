# Comparing the port with the Go client

Two checks, on the Go demo's synthetic DSS (`cmd/dku-demo` at the `go` tag):

- **HTTP server**: the same requests to the Go server (7799) and to `legato serve`
  (7800), JSON answers compared;
- **native front end**: the web page (headless Chrome on `legato serve`) and the
  native window (`LEGATO_SNAPSHOT`) captured at the same place, at 1400×900, then
  looked at side by side. No visual regression is accepted: sizes and colours
  are taken from `src/ui/assets` (app.css, *.js), never invented.

Both sides open in English unless the configuration says `"language": "fr"`:
compare them in the same language.

Everything the scripts produce goes into `$W` (by default `target/compare`, so
out of git).

## Once per machine

Rust (cargo), Go, Python 3, Chrome and a graphical session are needed (the
native window really opens to photograph itself). Linux or macOS: `cdp.py`
takes `google-chrome`, or the application on macOS (`CHROME=` for another
path); the scripts use neither GNU's `sed -i` nor `timeout`. On a Retina
screen the native capture is 2800×1800: bring it down to 1400×900 before
comparing it.

    sh tools/compare/setup.sh

`setup.sh` takes the demo out of the `go` tag (`git archive`), patches it to
print its addresses (`DSS dev=… prod=…`, `SNOWFLAKE …`), builds it in
`$W/demo`, creates `$W/venv` with Pillow and builds `legato` in debug. Run it
again after the `go` tag moves.

## At every comparison

Several worktrees can compare at once: each has its `$W`, and its ports
(`GO_PORT`, `RS_PORT`, `CDP_PORT`, by default 7799, 7800, 9333); `fresh.sh`
only stops the processes of its own `$W`.

    sh tools/compare/fresh.sh          # fresh demo + legato serve + $W/rscfg
    SF=1 sh tools/compare/fresh.sh     # with the synthetic Snowflake
    DEMO_FLAGS=-latency\ 1500ms sh tools/compare/fresh.sh   # loading states

Server: one request per line (`METHOD path [JSON body]`):

    echo 'GET /api/flow?project=SINISTRES&instance=dev' | python3 tools/compare/compare.py

Duration fields are ignored, `null` equals `[]`. The demo's timestamps
(`modifiedOn`, `lastBuilt`, `builtAt`) differ from one request to the next:
that is not a gap. For a write, replay the same sequence on a fresh demo
through Go (`replay.py http://127.0.0.1:7799 go.jsonl < suite`), run
`fresh.sh` again, then through Rust (7800), and compare. The requests' values
must be encoded as `URLSearchParams` does, otherwise hyper refuses them.
Known quirk: the synthetic Snowflake answers a table name shared by several
projects (SINISTRES/clients) at the whim of Go's maps, on both sides; compare
distributions, not one answer.

Front end: the page, then the native window, in the same state:

    sh tools/compare/web_ds.sh $W/web.png [JS…]        # dataset panel (OBJ=, PROJ=, WAIT=)
    sh tools/compare/web_rows.sh $W/web.png [JS…]      # its Data view
    sh tools/compare/web_hist.sh / web_find.sh / web_err.sh / web_morph.sh   # recipe editor
    OBJ=contrats_enrichis sh tools/compare/native.sh $W/n.png "6:1235,828" 9

The web scripts click buttons by their English label.

`cdp.py URL OUT.png [JS…]` is the shared driver (click `#fit` first, as the
web scripts do: the first headless layout frames wrongly): each JS is
evaluated (promises awaited) 600 ms apart, the capture comes last. For
pixel differences, crop and assemble both PNGs with Pillow
(`$W/venv/bin/python`).

### Driving the native window (src/app/snapshot.rs)

- `LEGATO_SNAPSHOT=out.png`: capture `LEGATO_SNAPSHOT_AFTER` seconds (whole only:
  « 16.2 » falls back to 3 s) after launch, and never before the last event
  injected: to see the answer to a click at 11 s, give 13 or more.
- `LEGATO_SNAPSHOT_CLICKS="5:1235,828;7:1042,115"`: clicks, `seconds:x,y`
  (`5:r600,400`: right click).
- `LEGATO_SNAPSHOT_TYPE="2.5:contr"`: typing (`;` is the separator, it cannot be
  typed: save such a text through the page first).
- `LEGATO_SNAPSHOT_KEYS="3:Ctrl+S;4:Enter"`: keys.
- `LEGATO_SNAPSHOT_WHEEL="5:1200,400:-300,0"`: wheel (a negative dx scrolls
  right).
- `LEGATO_SNAPSHOT_SIZE=1400x700`: the window's size (1400×900 otherwise); on the
  page's side, `SIZE=1400x700` in front of `cdp.py`.
- `LEGATO_SNAPSHOT_HOLD=0.15`: a fixed-step clock after the last event, to freeze
  an animation at an instant; on the page's side,
  `document.getAnimations().forEach(a => { a.pause(); a.currentTime = MS })`.
  Captures to the exact time need the release build (a debug frame takes
  ~275 ms).

- `LEGATO_SNAPSHOT_FILM=1` (with `LEGATO_SNAPSHOT_HOLD`): every frame too, from the
  first event to the capture, `out-000.png`, `out-001.png`…, on the fixed
  clock from the first event on, the events included (frame n is the first
  event's second + n/60), and `LEGATO_SNAPSHOT_HOLD` after the last event (a
  drag is filmed this way, as a run of small drags); `blink.py out.png`
  (`$W/venv/bin/python`) looks for a blink there: a part of the window that
  changes for one frame and comes back the next. None is accepted.

    sh tools/compare/native.sh $W/f.png "" 9 LEGATO_SNAPSHOT_KEYS=6:Ctrl+K LEGATO_SNAPSHOT_HOLD=0.5 LEGATO_SNAPSHOT_FILM=1
    $W/venv/bin/python tools/compare/blink.py $W/f.png

### The README's GIFs

    sh tools/compare/fresh.sh && sh tools/compare/readme-gifs.sh

films each gesture of `readme-gifs.sh` (release build) and turns it into
`docs/*.gif` with `gif.py`, which draws the pointer and the keys pressed
over the frames: the window gets no pointer moves but wheel turns of 0,0,
and draws no cursor. A wrong coordinate shows in the GIF, not as an error:
look at them before committing. The script deletes `$W/rscfg/ui.json` before
each film, so that a theme or a recent project does not leak from one to the
next.

### Measuring the frame pacing

`LEGATO_FRAMES=out.tsv` writes one line per frame: seconds since launch, ms
since the previous frame, ms of CPU and GPU of the previous frame (the GPU
from `/proc/self/fdinfo`, i915 and the DRM drivers that report it; 0
elsewhere). `frames.py out.tsv FROM TO` draws the pacing and the costs from
it. Measure in release, window in front (without the focus, it waits for the
compositor at every frame, see `vendor/README.md`), the rest of the machine
quiet: 60 fps and almost nothing beyond 20 ms on a transition, zero frames at
rest (read the interval: it says whether something asks for frames for no
reason). Reading the file slows each frame by about 1 ms.

    cargo build --release
    timeout 12 env LEGATO_CONFIG_DIR=$W/rscfg LEGATO_DEV_API_KEY=demo HOME=$W LEGATO_FRAMES=$W/f.tsv \
      LEGATO_SNAPSHOT=$W/x.png LEGATO_SNAPSHOT_AFTER=6 LEGATO_SNAPSHOT_KEYS=3:Ctrl+K target/release/legato native SINISTRES
    python3 tools/compare/frames.py $W/f.tsv 3 3.6

Useful coordinates (window 1400×900, object selected on opening, English
labels): « Edit the code » / « Settings and data » 1235,828; in the dataset
panel, segments Data 1042,115 and Compare 1179,115; « + Filter » 1316,156,
« ⋯ » 1361,156; in the ⋯ menu (x 1250): Columns y 220, Draw 247, Count 274,
Copy 301, Compare 340. The English labels are not the French ones' width:
check these coordinates again before relying on them.

### Traps

- The first cold launch is slow: a click too early lands before the flow has
  settled on the object. Give the first click ≥ 6 s, and launch once more if
  the object is not selected.
- If `LEGATO_SNAPSHOT` writes nothing (timeout, empty `$W/native.log`), the
  graphical session may be locked (`loginctl show-session <id> -p
  LockedHint`): no frame is rendered any more. Check the PNGs' time, an old
  file passes for a result.
- `legato` without arguments opens a real browser, and `POST /api/doc/open`
  really runs `xdg-open`: never in a comparison loop. The scripts set
  `HOME=$W`, because `legato serve` writes into HOME (exports, histories).
- Useful demo objects: SINISTRES/compute_contrats_par_client (several saves
  and a bundle, for History); SINISTRES/compute_export_bi and
  TARIFICATION/compute_modele_tarif differ between dev and prod
  (`cmd/dku-demo/drift.go`); contrats_enrichis, contrats_par_agence,
  sinistres_scores, portefeuille_tarife have different schemas on prod.

## Memory and latency against the Go client

`serve_bench.py SCALE` runs the Go client's server and `legato serve` in turn
on the demo with SINISTRES repeated SCALE times, and prints the flow read
cold, cached and refreshed, the column index and the memory; `memory.sh
SCALE` opens both windows and prints their resident memory 11 s in, the Go
one's WebKit processes counted. Both need a release build and the Go client
built from the `go` tag:

    git worktree add ../dku-go go && (cd ../dku-go && go build -o "$PWD/../legato/target/compare/dku" ./cmd/dku)
    python3 tools/compare/serve_bench.py 100
    sh tools/compare/memory.sh 100
