"""Draws footprint.svg and footprint.zh-CN.svg from the table in README.md."""

import re
from pathlib import Path

INK, MUTED, LINE = "#191919", "#666666", "#d9d9d9"
RUST, ORIGINAL = "#257de0", "#f47230"
WIDTH, LEFT, RIGHT, BAR, ROW = 820, 190, 130, 20, 30

here = Path(__file__).parent
README = (here.parents[1] / "README.md").read_text(encoding="utf-8")


def row(name):
    """The numbers in the row of the table that starts with `name`."""
    cells = re.search(rf"^\| {re.escape(name)} \|(.*)$", README, re.M)[1]
    return [float(number) for number in re.findall(r"[\d.]+", cells)]


# (title, unit, [Rust port, G-Helper], shared .NET runtime).
PANELS = [
    (("CPU time in 60 seconds, soon after start", "刚启动后 60 秒内的 CPU 时间"), "ms", row("CPU time in 60 seconds, soon after start"), 0),
    (("RAM: private memory, soon after start", "内存：私有内存，刚启动后"), "MB", row("RAM, private memory, soon after start"), 0),
    (("RAM: private memory, later", "内存：私有内存，过一段时间"), "MB", row("RAM, private memory, later"), 0),
    (("Disk space", "磁盘占用"), "MB", row("Disk, program"), *row("Disk, .NET 10 Desktop Runtime")),
]
WORDS = [
    ("Resource use: Rust port and G-Helper", "资源占用：Rust 版与 G-Helper"),
    ("Only the tray icon. One GA401QM laptop, Windows 11. Shorter is better.",
     "只有托盘图标。一台 GA401QM，Windows 11。越短越好。"),
    ("Rust port", "Rust 版"),
    ("G-Helper", "G-Helper"),
    ("Hatched: .NET 10 Desktop Runtime, shared with other apps and not needed by the Rust port.",
     "斜线：.NET 10 桌面运行时，可与其他程序共用；Rust 版不需要。"),
    ("CPU: once both programs are idle, there is hardly a difference.",
     "CPU：两个程序闲下来以后几乎没有差别。"),
]


def bar(x, y, width, fill):
    r = min(4, width)
    return (f'<path d="M{x:.1f} {y}h{width - r:.1f}a{r} {r} 0 0 1 {r} {r}v{BAR - 2 * r}'
            f'a{r} {r} 0 0 1 -{r} {r}h-{width - r:.1f}z" fill="{fill}"/>')


def draw(language):
    say = lambda pair: pair[language]
    out, y = [], 92
    for title, unit, values, runtime in PANELS:
        out.append(f'<text x="24" y="{y}" class="b">{say(title)}</text>')
        y += 12
        scale = (WIDTH - LEFT - RIGHT) / (max(values) + runtime)
        for index, value in enumerate(values):
            name, fill = say(WORDS[2 + index]), (RUST, ORIGINAL)[index]
            width, label = value * scale, f"{value:g} {unit}"
            out.append(f'<text x="{LEFT - 10}" y="{y + 15}" text-anchor="end" class="m">{name}</text>')
            if index == 1 and runtime:
                out.append(f'<rect x="{LEFT}" y="{y}" width="{width:.1f}" height="{BAR}" fill="{fill}"/>')
                start, more = LEFT + width + 2, runtime * scale - 2
                out.append(bar(start, y, more, "url(#hatch)"))
                width, label = width + 2 + more, f"{value:g} + {runtime:g} {unit}"
            else:
                out.append(bar(LEFT, y, width, fill))
            out.append(f'<text x="{LEFT + width + 8:.1f}" y="{y + 15}">{label}</text>')
            y += ROW
        out.append(f'<path d="M{LEFT} {y - 2 * ROW - 4}v{2 * ROW - 2}" stroke="{LINE}"/>')
        y += 26
    for note in WORDS[4:]:
        out.append(f'<text x="24" y="{y - 4}" class="m">{say(note)}</text>')
        y += 22
    height = y - 6
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {height}" width="{WIDTH}" height="{height}" role="img" aria-label="{say(WORDS[0])}">
<style>text{{font:14px "Segoe UI","Noto Sans","Noto Sans CJK SC","Microsoft YaHei",sans-serif;fill:{INK}}}.m{{fill:{MUTED}}}.b{{font-weight:600}}.t{{font-size:19px;font-weight:600}}</style>
<defs><pattern id="hatch" width="7" height="7" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="7" height="7" fill="#fbd3bd"/><path d="M0 0v7" stroke="{ORIGINAL}" stroke-width="3"/></pattern></defs>
<rect width="100%" height="100%" rx="8" fill="#ffffff"/>
<text x="24" y="34" class="t">{say(WORDS[0])}</text>
<text x="24" y="58" class="m">{say(WORDS[1])}</text>
{chr(10).join(out)}
</svg>
'''


(here / "footprint.svg").write_text(draw(0), encoding="utf-8")
(here / "footprint.zh-CN.svg").write_text(draw(1), encoding="utf-8")
