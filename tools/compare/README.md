# Capturing the native window

The window is driven and photographed on the Go demo's synthetic DSS
(`cmd/dku-demo` at the `go` tag): a capture at a given instant, a film of a
gesture frame by frame, the README's GIFs, the frame pacing.

The window opens in English unless the configuration says `"language": "fr"`.

Everything the scripts produce goes into `$W` (by default `target/compare`, so
out of git).

## Once per machine

Rust (cargo), Go, Python 3 and a graphical session are needed (the window
really opens to photograph itself). Linux or macOS; the scripts use neither
GNU's `sed -i` nor `timeout`. On a Retina screen a capture is 2800×1800.

    sh tools/compare/setup.sh

`setup.sh` takes the demo out of the `go` tag (`git archive`), patches it to
print its addresses (`DSS dev=… prod=…`, `SNOWFLAKE …`), builds it in
`$W/demo`, creates `$W/venv` with Pillow and builds `legato` in debug. Run it
again after the `go` tag moves.

## At every capture

Several worktrees can capture at once: each has its `$W` and its demo port
(`GO_PORT`, 7799 by default); `fresh.sh` only stops the demo of its own `$W`.

    sh tools/compare/fresh.sh          # fresh demo + $W/rscfg
    SF=1 sh tools/compare/fresh.sh     # with the synthetic Snowflake
    DEMO_FLAGS=-latency\ 1500ms sh tools/compare/fresh.sh   # loading states

    OBJ=contrats_enrichis sh tools/compare/native.sh $W/n.png "6:1235,828" 9

Known quirk: the synthetic Snowflake answers a table name shared by several
projects (SINISTRES/clients) at the whim of Go's maps.

### Driving the window (src/app/snapshot.rs)

- `LEGATO_SNAPSHOT=out.png`: capture `LEGATO_SNAPSHOT_AFTER` seconds (whole only:
  « 16.2 » falls back to 3 s) after launch, and never before the last event
  injected: to see the answer to a click at 11 s, give 13 or more.
- `LEGATO_SNAPSHOT_CLICKS="5:1235,828;7:1042,115"`: clicks, `seconds:x,y`
  (`5:r600,400`: right click).
- `LEGATO_SNAPSHOT_TYPE="2.5:contr"`: typing (`;` is the separator, it cannot be
  typed).
- `LEGATO_SNAPSHOT_KEYS="3:Ctrl+S;4:Enter"`: keys.
- `LEGATO_SNAPSHOT_WHEEL="5:1200,400:-300,0"`: wheel (a negative dx scrolls
  right).
- `LEGATO_SNAPSHOT_SIZE=1400x700`: the window's size (1400×900 otherwise).
- `LEGATO_SNAPSHOT_HOLD=0.15`: a fixed-step clock after the last event, to freeze
  an animation at an instant. Captures to the exact time need the release
  build (a debug frame takes ~275 ms).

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

    SF=1 sh tools/compare/fresh.sh && sh tools/compare/readme-gifs.sh

films each gesture of `readme-gifs.sh` (release build) and turns it into
`docs/*.gif` with `gif.py`, which draws the pointer and the keys pressed
over the frames: the window gets no pointer moves but wheel turns of 0,0,
and draws no cursor. A wrong coordinate shows in the GIF, not as an error:
look at them before committing. The script deletes `$W/rscfg/ui.json` before
each film, so that a theme or a recent project does not leak from one to the
next; between two captures by hand, run `fresh.sh` again for the same reason.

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
- Opening an exported document runs `open` or `xdg-open` for real: never in a
  capture loop. The scripts set `HOME=$W`, because the window writes into HOME
  (exports, histories).
- Useful demo objects: SINISTRES/compute_contrats_par_client (several saves
  and a bundle, for History); SINISTRES/compute_export_bi and
  TARIFICATION/compute_modele_tarif differ between dev and prod
  (`cmd/dku-demo/drift.go`); contrats_enrichis, contrats_par_agence,
  sinistres_scores, portefeuille_tarife have different schemas on prod.
