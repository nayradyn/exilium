#!/usr/bin/env python3
"""Render the project markdown into a static GitHub Pages site (docs/).

No third-party dependencies: a small, deliberately limited Markdown subset
(headings, paragraphs, lists, tables, fenced code, inline code/bold/links/images)
is enough for this repo's docs and keeps the build reproducible offline.

Usage: python3 scripts/build_site.py
Output: docs/index.html, docs/guide.html, docs/disk.html, docs/site.css
"""

from __future__ import annotations

import html
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"

PAGES = [
    ("index.html", "README.md", "Overview"),
    ("guide.html", "docs/GUIDE.md", "Guide"),
    ("disk.html", "docs/DISK.md", "Disk policy"),
]

CSS = """
:root{--bg:#0b0d12;--panel:#12151c;--fg:#d7dce5;--muted:#8b93a3;--accent:#e7b25a;
--accent2:#6ea8fe;--line:#232936;--code:#0f1218}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);
font:16px/1.65 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,Helvetica,Arial,sans-serif}
header{position:sticky;top:0;z-index:10;background:rgba(11,13,18,.94);
border-bottom:1px solid var(--line);backdrop-filter:blur(8px)}
header .inner{max-width:980px;margin:0 auto;padding:12px 24px;display:flex;
align-items:center;gap:22px;flex-wrap:wrap}
header a.brand{color:var(--fg);font-weight:700;text-decoration:none;letter-spacing:.2px}
header a.brand span{color:var(--accent)}
nav a{color:var(--muted);text-decoration:none;margin-right:16px;font-size:14px}
nav a:hover,nav a.active{color:var(--accent2)}
main{max-width:980px;margin:0 auto;padding:36px 24px 96px}
h1{font-size:2rem;line-height:1.2;margin:0 0 .4em;letter-spacing:-.02em}
h2{margin-top:2.2em;padding-bottom:.3em;border-bottom:1px solid var(--line);font-size:1.4rem}
h3{margin-top:1.6em;font-size:1.12rem;color:var(--accent)}
p,li{color:var(--fg)}
a{color:var(--accent2)}
code{background:var(--code);border:1px solid var(--line);border-radius:4px;
padding:.1em .35em;font:13.5px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace}
pre{background:var(--code);border:1px solid var(--line);border-radius:8px;
padding:14px 16px;overflow:auto}
pre code{background:none;border:0;padding:0;font-size:13px}
table{border-collapse:collapse;width:100%;margin:1em 0;font-size:14.5px;display:block;overflow:auto}
th,td{border:1px solid var(--line);padding:8px 12px;text-align:left;vertical-align:top}
th{background:var(--panel);font-weight:600;color:var(--muted);text-transform:uppercase;
font-size:12px;letter-spacing:.04em}
tr:nth-child(even) td{background:rgba(255,255,255,.015)}
img{max-width:100%;border:1px solid var(--line);border-radius:8px;margin:14px 0}
blockquote{margin:1em 0;padding:.2em 1em;border-left:3px solid var(--accent);color:var(--muted)}
hr{border:0;border-top:1px solid var(--line);margin:2.4em 0}
footer{max-width:980px;margin:0 auto;padding:24px;color:var(--muted);font-size:13px;
border-top:1px solid var(--line)}
"""


def inline(text: str) -> str:
    """Inline markdown: code, images, links, bold, emphasis."""
    parts: list[str] = []
    # Split on inline code first so its contents are never re-processed.
    for i, chunk in enumerate(re.split(r"(`[^`]+`)", text)):
        if chunk.startswith("`") and chunk.endswith("`") and len(chunk) > 2:
            parts.append(f"<code>{html.escape(chunk[1:-1])}</code>")
            continue
        out = html.escape(chunk, quote=False)
        out = re.sub(r"!\[([^\]]*)\]\(([^)]+)\)", r'<img alt="\1" src="\2">', out)
        out = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", r'<a href="\2">\1</a>', out)
        out = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", out)
        out = re.sub(r"(?<![\w*])\*([^*\n]+)\*(?![\w*])", r"<em>\1</em>", out)
        parts.append(out)
    return "".join(parts)


def render(md: str) -> str:
    lines = md.splitlines()
    out: list[str] = []
    i = 0
    in_list = False
    while i < len(lines):
        line = lines[i]
        stripped = line.strip()

        if stripped.startswith("```"):
            if in_list:
                out.append("</ul>")
                in_list = False
            lang = stripped[3:].strip()
            i += 1
            buf = []
            while i < len(lines) and not lines[i].strip().startswith("```"):
                buf.append(lines[i])
                i += 1
            i += 1
            cls = f' class="language-{lang}"' if lang else ""
            out.append(f"<pre><code{cls}>{html.escape(chr(10).join(buf))}</code></pre>")
            continue

        if stripped.startswith("|") and i + 1 < len(lines) and re.match(
            r"^\|[\s:|-]+\|$", lines[i + 1].strip()
        ):
            if in_list:
                out.append("</ul>")
                in_list = False
            header = [c.strip() for c in stripped.strip("|").split("|")]
            i += 2
            rows = []
            while i < len(lines) and lines[i].strip().startswith("|"):
                rows.append([c.strip() for c in lines[i].strip().strip("|").split("|")])
                i += 1
            out.append("<table><thead><tr>")
            out.extend(f"<th>{inline(c)}</th>" for c in header)
            out.append("</tr></thead><tbody>")
            for r in rows:
                out.append("<tr>" + "".join(f"<td>{inline(c)}</td>" for c in r) + "</tr>")
            out.append("</tbody></table>")
            continue
        if stripped.startswith("|"):
            # A table without a separator row: render it as plain text.
            if in_list:
                out.append("</ul>")
                in_list = False
            out.append(f"<p>{inline(stripped)}</p>")
            i += 1
            continue

        m = re.match(r"^(#{1,6})\s+(.*)$", stripped)
        if m:
            if in_list:
                out.append("</ul>")
                in_list = False
            level = len(m.group(1))
            text = inline(m.group(2))
            anchor = re.sub(r"[^a-z0-9]+", "-", m.group(2).lower()).strip("-")
            out.append(f'<h{level} id="{anchor}">{text}</h{level}>')
            i += 1
            continue

        if re.match(r"^[-*]\s+", stripped) or re.match(r"^\d+\.\s+", stripped):
            if not in_list:
                out.append("<ul>")
                in_list = True
            item = re.sub(r"^([-*]|\d+\.)\s+", "", stripped)
            out.append(f"<li>{inline(item)}</li>")
            i += 1
            continue

        if in_list:
            out.append("</ul>")
            in_list = False

        if stripped in ("", "---"):
            if stripped == "---":
                out.append("<hr>")
            i += 1
            continue

        if stripped.startswith(">"):
            out.append(f"<blockquote>{inline(stripped.lstrip('> '))}</blockquote>")
            i += 1
            continue

        out.append(f"<p>{inline(stripped)}</p>")
        i += 1

    if in_list:
        out.append("</ul>")
    return "\n".join(out)


def page(title: str, body: str, active: str) -> str:
    # The site is served from docs/, so repository-relative paths lose their
    # leading docs/ and markdown links point at the rendered pages.
    body = body.replace('src="docs/screenshots/', 'src="screenshots/')
    body = body.replace('href="docs/GUIDE.md"', 'href="guide.html"')
    body = body.replace('href="docs/DISK.md"', 'href="disk.html"')
    body = body.replace('href="README.md"', 'href="index.html"')
    nav = "".join(
        f'<a href="{name}"{" class=active" if name == active else ""}>{label}</a>'
        for name, _, label in PAGES
    )
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{html.escape(title)} — Exiled Exchange RS</title>
<link rel="stylesheet" href="site.css">
</head><body>
<header><div class="inner">
<a class="brand" href="index.html">Exiled <span>Exchange</span> RS</a>
<nav>{nav}<a href="https://github.com/">GitHub</a></nav>
</div></header>
<main>{body}</main>
<footer>Exiled Exchange RS — MIT. Generated from the repository markdown by
<code>scripts/build_site.py</code>.</footer>
</body></html>
"""


def main() -> None:
    (DOCS / "site.css").write_text(CSS.strip() + "\n", encoding="utf-8")
    for out_name, src, label in PAGES:
        md = (ROOT / src).read_text(encoding="utf-8")
        (DOCS / out_name).write_text(page(label, render(md), out_name), encoding="utf-8")
        print(f"wrote docs/{out_name} from {src}")
    # GitHub Pages: serve docs/ as-is (no Jekyll processing).
    (DOCS / ".nojekyll").write_text("", encoding="utf-8")


if __name__ == "__main__":
    main()
