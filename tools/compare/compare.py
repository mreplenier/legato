"""Asks the Go server and the Rust server the same questions and reports where
their JSON answers differ. Timing fields are ignored; null and [] are equal;
numbers compare as numbers."""
import json, os, re, sys, urllib.request

GO = "http://127.0.0.1:" + (os.environ.get("GO_PORT") or "7799")
RS = "http://127.0.0.1:" + (os.environ.get("RS_PORT") or "7800")
IGNORED = {"fetchMs", "layoutMs", "fetchedAt", "readMs", "elapsedMs", "cached", "savedAt"}
# The Go client was called dku: its name and the Rust one's (Legato, LEGATO_*
# variables, app_ SQL aliases) read the same. DKU_DST_/DKU_SRC_ are DSS's.
ALIAS = re.compile(r"\b(?:dku|app)_(apercu|lignes)\b", re.I)
NAME = re.compile(r"\b(?:dku|legato|Legato)\b|\b(?:dku|legato)(?=-doc-theme)|\b(?:DKU|LEGATO)_(?!DST_|SRC_)(?=[A-Z<])")


def token(base):
    page = urllib.request.urlopen(base + "/").read().decode()
    return re.search(r'window\.(?:DKU|LEGATO)_TOKEN = "([0-9a-f]+)"', page).group(1)


def ask(base, tok, path, method="GET", body=None):
    req = urllib.request.Request(base + path, method=method, headers={"X-DKU-Token": tok, "X-Legato-Token": tok, "Content-Type": "application/json"},
                                 data=json.dumps(body).encode() if body is not None else None)
    try:
        with urllib.request.urlopen(req) as r:
            return r.status, json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            return e.code, json.loads(raw)
        except ValueError:
            return e.code, raw.decode()


def norm(v):
    if isinstance(v, dict):
        return {k: norm(x) for k, x in v.items() if k not in IGNORED}
    if isinstance(v, list):
        return [norm(x) for x in v]
    if isinstance(v, str):
        return NAME.sub("APP", ALIAS.sub(lambda m: "app_" + m.group(1).lower(), v))
    if isinstance(v, bool) or v is None:
        return v
    if isinstance(v, (int, float)):
        return float(v)
    return v


def diff(a, b, path=""):
    if isinstance(a, dict) and isinstance(b, dict):
        for k in a:
            if k not in b:
                if a[k] in (None, [], {}):
                    continue
                return f"{path}.{k} only in go: {json.dumps(a[k])[:200]}"
            d = diff(a[k], b[k], f"{path}.{k}")
            if d:
                return d
        for k in b:
            if k not in a and b[k] not in (None, [], {}):
                return f"{path}.{k} only in rust: {json.dumps(b[k])[:200]}"
        return None
    if isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            return f"{path}: len {len(a)} vs {len(b)}"
        for i, (x, y) in enumerate(zip(a, b)):
            d = diff(x, y, f"{path}[{i}]")
            if d:
                return d
        return None
    if a in (None, []) and b in (None, []):
        return None
    if isinstance(a, float) and isinstance(b, float) and abs(a - b) < 1e-6:
        return None
    return None if a == b else f"{path}: go {json.dumps(a)[:200]} vs rust {json.dumps(b)[:200]}"


def main():
    gt, rt = token(GO), token(RS)
    checks = [l.split(None, 2) for l in sys.stdin.read().splitlines() if l.strip() and not l.startswith("#")]
    bad = 0
    for c in checks:
        method, path = c[0], c[1]
        body = json.loads(c[2]) if len(c) > 2 else None
        gs, gb = ask(GO, gt, path, method, body)
        rs, rb = ask(RS, rt, path, method, body)
        d = None if gs == rs else f"status go {gs} vs rust {rs}"
        d = d or diff(norm(gb), norm(rb))
        print(("ok   " if not d else "DIFF ") + method + " " + path + ("" if not d else "\n     " + d))
        bad += bool(d)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
