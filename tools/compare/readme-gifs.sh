#!/bin/sh
# readme-gifs.sh: films the README's GIFs (docs/*.gif) in the native window
# on a fresh demo with its Snowflake (SF=1 fresh.sh first), release build, 1400×900. Each gesture is
# filmed on the fixed clock (LEGATO_SNAPSHOT_FILM), then gif.py draws the
# pointer and the keys over it. The pointer is moved by wheel turns of 0,0.
. "$(dirname "$0")/env.sh"
cd "$R" && cargo build --release || exit 1
PY=$W/venv/bin/python

# glide "t:x,y;t:x,y…": the wheel events that move the pointer along it.
glide() {
  python3 -c '
import sys
p = [(float(t), *map(float, xy.split(","))) for t, xy in (s.split(":") for s in sys.argv[1].split(";"))]
out = []
for (t0, x0, y0), (t1, x1, y1) in zip(p, p[1:]):
    n = max(1, round((t1 - t0) / 0.05)) if (x0, y0) != (x1, y1) else 0
    for k in range(n + 1):
        u = k / n if n else 0; e = u * u * (3 - 2 * u)
        out.append(f"{t0 + (t1 - t0) * u:.3f}:{x0 + (x1 - x0) * e:.0f},{y0 + (y1 - y0) * e:.0f}:0,0")
print(";".join(out))' "$1"
}
# wheel T X,Y N: N notches towards the screen from T on, 60 ms apart.
wheel() { python3 -c "import sys; t,xy,n=sys.argv[1:]; print(';'.join(f'{float(t)+0.06*k:.2f}:{xy}:0,40' for k in range(int(n))))" "$@"; }
# film NAME OBJ HOLD VAR=value…: the frames in $W/gif/NAME/.
film() {
  NAME=$1; OBJ=$2; HOLD=$3; shift 3
  rm -rf "$W/gif/$NAME"; mkdir -p "$W/gif/$NAME"; rm -f "$W/rscfg/ui.json"
  timeout 300 env LEGATO_CONFIG_DIR="$W/rscfg" LEGATO_DEV_API_KEY=demo LEGATO_PROD_API_KEY=demo HOME="$W" \
    LEGATO_SNAPSHOT="$W/gif/$NAME/f.png" LEGATO_SNAPSHOT_HOLD=$HOLD LEGATO_SNAPSHOT_FILM=1 LEGATO_SNAPSHOT_SIZE=1400x900 "$@" \
    target/release/legato native "SINISTRES${OBJ:+/$OBJ}" > "$W/gif/$NAME/log" 2>&1
}

# The flow: the map zoomed into until its zones open, a dataset clicked
# (its lineage in waves), isolated, then the whole flow back.
P="7:900,700;7.5:640,470;8.6:640,470;9.2:730,628;16:730,628"
film flow "" 1.6 "LEGATO_SNAPSHOT_WHEEL=$(glide "7:900,700;7.5:640,470");$(wheel 7.6 640,470 12);$(glide "8.6:640,470;9.2:730,628")" \
  LEGATO_SNAPSHOT_CLICKS=9.4:730,628 "LEGATO_SNAPSHOT_KEYS=11.6:I;14:I"
$PY tools/compare/gif.py "$W/gif/flow/f.png" docs/flow.gif 7 --path "$P" \
  --keys "7.6:Scroll · zoom;11.6:I · isolate the lineage;14:I · the whole flow back"

# The column lineage: opened on contrats_enrichis, a copied column and an
# aggregate hovered, then back to the flow.
P="7:300,200;10:300,200;10.6:526,509;12.6:526,509;13.3:818,626;14.8:818,626"
film columns contrats_enrichis 1.4 "LEGATO_SNAPSHOT_WHEEL=$(glide "$P")" "LEGATO_SNAPSHOT_KEYS=7.8:Shift+L;15.2:Escape"
$PY tools/compare/gif.py "$W/gif/columns/f.png" docs/columns.gif 7 --path "$P" \
  --keys "7.8:⇧ Shift + L · column lineage;15.2:Esc · back to the flow"

# The palette: a dataset found and flown to, then the code of the instance.
TYPE=$(python3 -c "
a = [(8.0 + 0.09 * k, c) for k, c in enumerate('par_agence')] + [(12.0 + 0.09 * k, c) for k, c in enumerate('\$count(distinct')]
print(';'.join(f'{t:.2f}:{c}' for t, c in a))")
film palette "" 2 LEGATO_SNAPSHOT_WHEEL=7:1000,600:0,0 "LEGATO_SNAPSHOT_KEYS=7.4:Ctrl+K;9.6:Enter;11.4:Ctrl+K" "LEGATO_SNAPSHOT_TYPE=$TYPE"
$PY tools/compare/gif.py "$W/gif/palette/f.png" docs/palette.gif 7 \
  --keys "7.4:Ctrl + K;9.6:Enter · fly to it;11.4:Ctrl + K · \$ searches the code of every script"

# The theme: dark and back, the wipe spreading from the button.
P="7:560,420;7.8:560,420;8.6:1229,27;9.4:1229,27;10:900,600;11.4:900,600;12:1229,27;12.8:1229,27;13.4:900,600"
film theme contrats_enrichis 1.4 "LEGATO_SNAPSHOT_WHEEL=$(wheel 7.0 560,420 12);$(glide "$P")" "LEGATO_SNAPSHOT_CLICKS=8.8:1229,27;12.2:1229,27"
$PY tools/compare/gif.py "$W/gif/theme/f.png" docs/theme.gif 7 --path "$P"

# The editor: a condition typed with the completion (a column, then a
# project variable), then the script compared with prod's.
P="7.4:1300,700;8:1150,564;13.2:1150,564;13.8:960,114;16.5:960,114"
TYPE=$(python3 -c "
a = [(8.9 + 0.09 * k, c) for k, c in enumerate('AND     t.mon')] + [(11.6 + 0.09 * k, c) for k, c in enumerate(' >= seuil')]
print(';'.join(f'{t:.2f}:{c}' for t, c in a))")
film editor compute_contrats_enrichis 2.5 "LEGATO_SNAPSHOT_WHEEL=$(glide "$P")" "LEGATO_SNAPSHOT_KEYS=7:E;8.6:Enter;10.9:Enter;13:Enter" \
  "LEGATO_SNAPSHOT_CLICKS=8.2:1150,564;14:960,114" "LEGATO_SNAPSHOT_TYPE=$TYPE"
$PY tools/compare/gif.py "$W/gif/editor/f.png" docs/editor.gif 7 --path "$P" \
  --keys "7:E · edit the script;10.9:Enter · complete;13:Enter · a project variable;14:Compare · against prod"

# The console: a Snowflake dataset's table queried and run.
film console contrats_enrichis 3 "LEGATO_SNAPSHOT_KEYS=7:Shift+Q;8.6:Ctrl+Enter"
$PY tools/compare/gif.py "$W/gif/console/f.png" docs/console.gif 7 \
  --keys "7:⇧ Shift + Q · query its table;8.6:Ctrl + Enter · run it on Snowflake"
rm -f "$W/rscfg/ui.json"
