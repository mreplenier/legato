#!/usr/bin/env python3
"""Draws docs/roadmap-{light,dark}.svg, the README's roadmap, in app.css's tokens: legato's
versions (on top of DSS today, on top of dbt next, on its own later) flowing into one shared
core and one window, each status in one colour (Done green, Now violet, Next blue, Later grey).

Run from the repository root: python3 tools/compare/readme-roadmap.py
"""

THEMES = {
    "light": dict(bg="#fafafa", panel="#ffffff", hover="#f0f1f4", edge="rgba(0,0,0,0.16)",
                  card="rgba(0,0,0,0.10)", text="#16181d", dim="#5f636b", faint="#70757e",
                  accent="#5c49c9", ok="#157560", next="#2563c9", later="#6b7078",
                  wash=0.12, chipedge=0.34, dots="rgba(0,0,0,0.10)", shadow="0.08"),
    "dark": dict(bg="#0e0f11", panel="#1a1b1f", hover="#232429", edge="rgba(255,255,255,0.12)",
                 card="rgba(255,255,255,0.12)", text="#ececef", dim="#9b9fa8", faint="#71757e",
                 accent="#7262e6", ok="#4cc9a6", next="#5b9bff", later="#9b9fa8",
                 wash=0.06, chipedge=0.5, dots="rgba(255,255,255,0.07)", shadow="0.35"),
}
# No web font in an <img>: the system's monospace, never a Courier fallback.
MONO = "ui-monospace, 'SF Mono', Menlo, Consolas, 'Liberation Mono', monospace"

# (status, title, description lines, engines, y, height)
VERSIONS = [
    ("Now", "On top of DSS", ["a DSS instance, through its API"], None, 40, 80),
    ("Next", "On top of dbt", ["a dbt project, models linked", "by their ref()"], None, 160, 80),
    ("Later", "On its own", ["SQL and Python scripts in git,", "run on any warehouse"], ["DuckDB", "Snowflake", "…"], 252, 124),
]
CORE = ["Flow and its layout", "Column lineage from the SQL", "SQL: complete, lint, format", "Diffs of flows and code"]

W, H = 1000, 392
SX, SW = 14, 252                     # the versions
CX, CY, CW, CH = 344, 74, 292, 230   # the shared core
WX, WY, WW, WH = 714, 86, 272, 196   # the window


def rgba(hex_, a):
    r, g, b = (int(hex_[i:i + 2], 16) for i in (1, 3, 5))
    return f"rgba({r},{g},{b},{a})"


def colour(t, status):
    return {"Done": t["ok"], "Now": t["accent"], "Next": t["next"], "Later": t["later"]}[status]


def chip(t, x, y, status):
    """A status chip whose top-left corner is (x, y)."""
    w = 12 + len(status) * 6.6
    c = colour(t, status)
    if status == "Now":
        style, fg = f'fill="{c}" stroke="none"', "#ffffff"
    elif status == "Later":
        style, fg = f'fill="none" stroke="{t["edge"]}" stroke-dasharray="3 2"', t["dim"]
    else:
        dash = ' stroke-dasharray="3 2"' if status == "Next" else ""
        style, fg = f'fill="{rgba(c, t["wash"])}" stroke="{rgba(c, t["chipedge"])}"{dash}', c
    return (f'<rect x="{x}" y="{y}" width="{w:.0f}" height="20" rx="5" {style}/>'
            f'<text x="{x + w / 2:.1f}" y="{y + 14}" text-anchor="middle" font-size="11" '
            f'font-weight="600" fill="{fg}">{status}</text>')


def chip_right(t, right, y, status):
    return chip(t, right - (12 + len(status) * 6.6), y, status)


def link(t, x1, y1, x2, y2, status):
    """A link between two boxes: solid for what runs today, moving dashes for what is to come."""
    mx = (x1 + x2) / 2
    d = f"M{x1},{y1} C{mx},{y1} {mx},{y2} {x2},{y2}"
    if status == "Now":
        return f'<path d="{d}" fill="none" stroke="{t["accent"]}" stroke-width="2"/>'
    stroke = rgba(t["next"], 0.55) if status == "Next" else t["edge"]
    return (f'<path d="{d}" fill="none" stroke="{stroke}" stroke-width="1.5" stroke-dasharray="4 4">'
            '<animate attributeName="stroke-dashoffset" from="8" to="0" dur="0.8s" repeatCount="indefinite"/></path>')


def label(t, x, y, text):
    return f'<text x="{x}" y="{y}" font-size="11" font-weight="600" letter-spacing="0.6" fill="{t["faint"]}">{text}</text>'


def svg(t):
    o = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" '
         f'font-family="Inter, -apple-system, BlinkMacSystemFont, \'Segoe UI\', sans-serif">',
         '<defs>',
         f'<pattern id="dots" width="16" height="16" patternUnits="userSpaceOnUse">'
         f'<circle cx="1" cy="1" r="1" fill="{t["dots"]}"/></pattern>',
         f'<filter id="sh" x="-10%" y="-10%" width="120%" height="130%">'
         f'<feDropShadow dx="0" dy="1" stdDeviation="1.5" flood-color="#000" flood-opacity="{t["shadow"]}"/>'
         f'<feDropShadow dx="0" dy="8" stdDeviation="10" flood-color="#000" flood-opacity="{float(t["shadow"]) * 0.6:.2f}"/>'
         '</filter>',
         '</defs>',
         f'<rect width="{W}" height="{H}" rx="12" fill="{t["bg"]}"/>',
         f'<rect width="{W}" height="{H}" rx="12" fill="url(#dots)"/>']

    # links first, under the boxes
    for k, (status, _, _, _, y, h) in enumerate(VERSIONS):
        o.append(link(t, SX + SW, y + h / 2, CX, CY + 76 + k * 46, status))
    o.append(link(t, CX + CW, CY + CH / 2 - 6, WX, WY + WH / 2, "Now"))

    # the versions, today's above tomorrow's
    o.append(label(t, SX + 2, 30, "TODAY"))
    o.append(label(t, SX + 2, 150, "TOMORROW"))
    for status, title, lines, engines, y, h in VERSIONS:
        c = colour(t, status)
        if status == "Now":
            box = f'fill="{t["panel"]}" stroke="{c}" stroke-width="1.5" filter="url(#sh)"'
        else:
            edge = rgba(c, t["chipedge"]) if status == "Next" else t["edge"]
            box = f'fill="none" stroke="{edge}" stroke-dasharray="4 3"'
        o.append(f'<rect x="{SX}" y="{y}" width="{SW}" height="{h}" rx="10" {box}/>')
        o.append(f'<circle cx="{SX + 19}" cy="{y + 24}" r="3.5" fill="{c}"/>')
        if status == "Now":
            o.append(f'<circle cx="{SX + 19}" cy="{y + 24}" r="3" fill="none" stroke="{c}">'
                     '<animate attributeName="r" values="3;9" dur="1.6s" repeatCount="indefinite"/>'
                     '<animate attributeName="opacity" values="0.8;0" dur="1.6s" repeatCount="indefinite"/></circle>')
        o.append(f'<text x="{SX + 31}" y="{y + 28.5}" font-size="13" font-weight="600" fill="{t["text"]}">{title}</text>')
        o.append(chip_right(t, SX + SW - 14, y + 14, status))
        for j, line in enumerate(lines):
            o.append(f'<text x="{SX + 14}" y="{y + 56 + j * 17}" font-size="12" fill="{t["dim"]}">{line}</text>')
        x = SX + 14
        for e in engines or []:
            w = 16 + len(e) * 7.0
            o.append(f'<rect x="{x}" y="{y + 86}" width="{w:.0f}" height="22" rx="6" fill="{t["hover"]}" stroke="{t["card"]}"/>'
                     f'<text x="{x + w / 2:.1f}" y="{y + 101}" text-anchor="middle" font-size="11.5" '
                     f'fill="{t["text"]}" font-family="{MONO}">{e}</text>')
            x += w + 6

    # the shared core
    o.append(label(t, CX + 2, CY - 12, "ONE CORE"))
    o.append(f'<rect x="{CX}" y="{CY}" width="{CW}" height="{CH}" rx="12" fill="{t["panel"]}" stroke="{t["card"]}" filter="url(#sh)"/>')
    o.append(f'<text x="{CX + 16}" y="{CY + 30}" font-size="14" font-weight="600" fill="{t["text"]}">Shared core</text>')
    o.append(chip_right(t, CX + CW - 16, CY + 15, "Next"))
    for j, item in enumerate(CORE):
        y = CY + 48 + j * 36
        o.append(f'<rect x="{CX + 14}" y="{y}" width="{CW - 28}" height="28" rx="7" fill="{t["hover"]}" stroke="{t["card"]}"/>'
                 f'<circle cx="{CX + 27}" cy="{y + 14}" r="3" fill="{t["accent"]}"/>'
                 f'<text x="{CX + 38}" y="{y + 18.5}" font-size="12" fill="{t["text"]}">{item}</text>')
    o.append(f'<text x="{CX + 16}" y="{CY + CH - 20}" font-size="11.5" fill="{t["faint"]}">written once, for every source</text>')

    # the window, with a small flow in it
    o.append(label(t, WX + 2, WY - 12, "ONE WINDOW"))
    o.append(f'<rect x="{WX}" y="{WY}" width="{WW}" height="{WH}" rx="12" fill="{t["panel"]}" '
             f'stroke="{t["accent"]}" stroke-width="1.5" filter="url(#sh)"/>')
    o.append(f'<path d="M{WX},{WY + 34} H{WX + WW}" stroke="{t["card"]}"/>')
    o.append(f'<text x="{WX + 16}" y="{WY + 22}" font-size="12.5" font-weight="600" fill="{t["text"]}">legato</text>')
    o.append(f'<text x="{WX + 64}" y="{WY + 22}" font-size="12" fill="{t["faint"]}">/ every version</text>')
    o.append(chip_right(t, WX + WW - 16, WY + 7, "Now"))
    fx, fy = WX + 22, WY + 50
    nodes = [(fx, fy, t["next"]), (fx, fy + 44, t["next"]), (fx + 86, fy + 22, t["accent"]),
             (fx + 172, fy + 22, t["next"]), (fx + 86, fy + 80, t["accent"])]
    for a, b in [(0, 2), (1, 2), (2, 3), (1, 4)]:
        (x1, y1, _), (x2, y2, _) = nodes[a], nodes[b]
        mx = (x1 + 56 + x2) / 2
        o.append(f'<path d="M{x1 + 56},{y1 + 13} C{mx},{y1 + 13} {mx},{y2 + 13} {x2},{y2 + 13}" '
                 f'fill="none" stroke="{t["edge"]}" stroke-width="1.5"/>')
    for x, y, c in nodes:
        o.append(f'<rect x="{x}" y="{y}" width="56" height="26" rx="6" fill="{t["hover"]}" stroke="{t["card"]}"/>'
                 f'<rect x="{x + 8}" y="{y + 10}" width="6" height="6" rx="1.5" fill="{c}"/>'
                 f'<rect x="{x + 19}" y="{y + 11}" width="28" height="4" rx="2" fill="{t["card"]}"/>')
    o.append(f'<text x="{WX + 16}" y="{WY + WH - 16}" font-size="11.5" fill="{t["faint"]}">The Rust version, in development</text>')

    # where it comes from, under the window
    o.append(chip(t, WX, WY + WH + 22, "Done"))
    o.append(f'<text x="{WX + 52}" y="{WY + WH + 36}" font-size="12" fill="{t["dim"]}">The Go + WebView prototype</text>')
    o.append(f'<text x="{WX + 52}" y="{WY + WH + 54}" font-size="11.5" fill="{t["faint"]}" font-family="{MONO}">Sep → Nov 2026</text>')
    o.append('</svg>')
    return "\n".join(o) + "\n"


for name, t in THEMES.items():
    with open(f"docs/roadmap-{name}.svg", "w") as f:
        f.write(svg(t))
