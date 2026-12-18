"""Draws docs/speed.svg and docs/banner.svg for the README.

The numbers come from docs/benchmarks.md. Change them there first.
The README shows docs/banner.png, because the fonts in the SVG only exist on
Windows. Open banner.svg in a browser at 200% and save it as that PNG.
"""
from pathlib import Path

DOCS = Path(__file__).resolve().parent.parent / "docs"

PANELS = [
    # title, unit, (Ricochet, Alacritty, classic CMD window)
    ("Window appears", "ms", (59, 304, 73)),
    ("Key press to screen", "ms", (4.4, 4.6, 7.2)),
    ("Print a 1 MB file", "s", (0.77, 0.94, 2.07)),
    ("Memory, new window", "MB", (114, 147, 3)),
]
NAMES = ("Ricochet", "Alacritty", "CMD window")


def speed():
    out = ["""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 880 316" role="img" aria-labelledby="t d">
<title id="t">Ricochet, Alacritty and the CMD window compared. Lower is better.</title>
<desc id="d">""" + " ".join(
        f"{title}: " + ", ".join(f"{n} {v} {unit}" for n, v in zip(NAMES, values)) + "."
        for title, unit, values in PANELS) + """</desc>
<style>
:root{--bg:#fff;--fg:#1f2328;--muted:#59636e;--line:#d1d9e0;--ours:#d9541e;--other:#9aa4ae}
@media(prefers-color-scheme:dark){:root{--bg:#0d1117;--fg:#e6edf3;--muted:#9198a1;--line:#3d444d;--ours:#ff8a4c;--other:#59636e}}
text{font:13px -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;fill:var(--muted)}
.title{font-size:15px;font-weight:600;fill:var(--fg)}
.ours{fill:var(--fg);font-weight:600}
</style>
<rect x=".5" y=".5" width="879" height="315" rx="10" fill="var(--bg)" stroke="var(--line)"/>"""]
    for i, (title, unit, values) in enumerate(PANELS):
        left, top = 24 + i % 2 * 428, 34 + i // 2 * 142
        out.append(f'<text class="title" x="{left}" y="{top}">{title}</text>')
        for row, (name, value) in enumerate(zip(NAMES, values)):
            y = top + 18 + row * 30
            width = max(4, value / max(values) * 220)
            kind = ' class="ours"' if row == 0 else ""
            fill = "ours" if row == 0 else "other"
            x = left + 86
            out.append(f'<text{kind} x="{left}" y="{y + 13}">{name}</text>')
            # Rounded only where the bar ends.
            out.append(f'<path d="M{x} {y}h{width - 4:.1f}a4 4 0 0 1 4 4v10a4 4 0 0 1-4 4h-{width - 4:.1f}z" fill="var(--{fill})"/>')
            out.append(f'<text{kind} x="{x + width + 8:.1f}" y="{y + 13}">{value} {unit}</text>')
    out.append('<text x="24" y="302" style="font-size:12px">Medians on one PC. Lower is better in all four.</text>\n</svg>\n')
    return "\n".join(out)


def banner():
    """A beam hits the wall in CMD's colour and leaves in PowerShell's."""
    w, h, wall = 1200, 320, 1104
    lines = []
    for n in range(15):
        tip, opacity = wall - 10 - n * 24, (1 - n / 15) ** 1.4
        # Both halves run past the middle and are cut there, so the tip is sharp.
        for half, color, start, end in (("low", "#ff8a4c", h + 10, 150), ("high", "#5fa8e6", -10, 170)):
            lines.append(f'<line x1="{tip - h / 2 - 10:.0f}" y1="{start}" x2="{tip + 10}" y2="{end}" '
                         f'clip-path="url(#{half})" stroke="{color}" stroke-opacity="{opacity:.2f}"/>')
    lines = "\n".join(lines)
    logo = (DOCS / "logo.svg").read_text(encoding="utf-8")
    inner = logo[logo.index(">") + 1:logo.rindex("</svg>")]
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">
<defs><clipPath id="c"><rect width="{w}" height="{h}" rx="20"/></clipPath>
<clipPath id="high"><rect width="{w}" height="{h // 2}"/></clipPath><clipPath id="low"><rect y="{h // 2}" width="{w}" height="{h // 2}"/></clipPath>
<linearGradient id="fade" x1="600" x2="780" gradientUnits="userSpaceOnUse"><stop stop-color="#16130f"/><stop offset="1" stop-color="#16130f" stop-opacity="0"/></linearGradient></defs>
<g clip-path="url(#c)"><rect width="{w}" height="{h}" fill="#16130f"/>
<g stroke-width="7" stroke-linecap="square">{lines}</g>
<rect width="780" height="{h}" fill="url(#fade)"/>
<rect x="{wall}" width="20" height="{h}" fill="#f5efe6"/>
<svg x="64" y="76" width="92" height="92" viewBox="0 0 256 256">{inner}</svg>
<text x="178" y="148" font-family="Segoe UI Variable Display, Segoe UI" font-weight="650" font-size="84" letter-spacing="-3.2" fill="#f5efe6">Ricochet</text>
<text x="66" y="232" font-family="Segoe UI Variable Display, Segoe UI" font-size="27" letter-spacing="-.2" fill="#cfc8be">A Windows terminal that finds the right shell for you</text>
</g></svg>
"""


if __name__ == "__main__":
    (DOCS / "speed.svg").write_text(speed(), encoding="utf-8", newline="\n")
    (DOCS / "banner.svg").write_text(banner(), encoding="utf-8", newline="\n")
