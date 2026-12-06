#!/bin/sh
# setup.sh: builds what the comparisons need, once per machine — the Go demo
# from the repository's `go` tag (patched to print its DSS and Snowflake
# addresses), a venv with Pillow for image diffs, and legato's debug build.
set -e
. "$(dirname "$0")/env.sh"
rm -rf "$W/go" && mkdir -p "$W/go"
git -C "$R" archive go | tar -x -C "$W/go"
# perl rather than sed -i, which GNU and BSD (macOS) spell differently.
perl -pi -e 's|^(\s*)fmt.Printf\("Démo \(DSS synthétique\)|$1fmt.Printf("DSS dev=%s prod=%s\\n", design.URL, deployed.URL)\n$&|' "$W/go/cmd/dku-demo/main.go"
perl -pi -e 's|^(\s*)Account: sf.URL, |$1Account: func() string { fmt.Printf("SNOWFLAKE %s\\n", sf.URL); return sf.URL }(), |' "$W/go/cmd/dku-demo/main.go"
grep -q 'DSS dev=%s' "$W/go/cmd/dku-demo/main.go" && grep -q 'SNOWFLAKE %s' "$W/go/cmd/dku-demo/main.go"
(cd "$W/go" && go build -o "$W/demo" ./cmd/dku-demo)
[ -d "$W/venv" ] || { python3 -m venv "$W/venv" && "$W/venv/bin/pip" -q install pillow; }
(cd "$R" && cargo build)
