"""Draw docs/benchmarks.png from the measured samples. Needs rsvg-convert and the Inter font."""
import json
from pathlib import Path
import subprocess

HERE = Path(__file__).parent
project, cache, times = (json.loads((HERE / f"{name}.json").read_text())
                         for name in ("project", "cache", "times"))
razor = times["razor"]
INK, MUTED, RULE = "#16232a", "#465a63", "#d3d1c9"
PAPER, ACCENT, GRAY = "#f7f4ed", "#c23b14", "#8b979c"
WIDTH, LEFT, BAR, LIMIT = 1552, 56, 440, 6.0  # LIMIT: seconds that fill the bar area
SCALE = (1330 - BAR) / LIMIT

first = {name: project[key]["median_ms"] for name, key in [
    ("Indentforge", "indentforge"), ("CSharpier", "csharpier"),
    ("dotnet format", "dotnet-folder"), ("ReSharper CleanupCode", "jetbrains")]}
again = {name: cache[key].get("cache", cache[key]["no_cache"])["median_ms"] for name, key in [
    ("Indentforge", "indentforge"), ("CSharpier", "csharpier"),
    ("dotnet format", "dotnet-folder"), ("ReSharper CleanupCode", "jetbrains")]}
panels = [
    (f"Format {project['indentforge']['files']} C# files", "original sources", first),
    ("Run it again, nothing changed", "each tool with its own cache, dotnet format has none", again),
    (f"Format {razor['files']} Razor files", "original sources",
     {name: razor["batch"][key]["median_ms"]
      for name, key in [("Indentforge", "indentforge"), ("RazorFmt", "razorfmt")]}),
]
# The fixed texts below rely on these facts. Update them together with the samples.
assert all((name == "ReSharper CleanupCode") == (ms / 1000 > LIMIT)
           for _, _, rows in panels for name, ms in rows.items()), "adjust LIMIT"
assert project["dotnet-folder"]["median_ms"] < project["dotnet"]["median_ms"]
assert cache["dotnet-folder"]["no_cache"]["median_ms"] < cache["dotnet"]["no_cache"]["median_ms"]
assert {len(tool["samples_ms"]) for tool in project.values()} == {5}
assert {len(tool["samples_ms"]) for tool in razor["batch"].values()} == {7}
out = []


def text(x, y, value, size=30, weight=500, fill=MUTED, anchor="start"):
    out.append(f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" fill="{fill}" '
               f'text-anchor="{anchor}">{value}</text>')


def rule(y):
    out.append(f'<path d="M{LEFT} {y}H{WIDTH - LEFT}" stroke="{RULE}" stroke-width="2"/>')


def seconds(s):
    return f"{s:.0f} s" if s >= 10 else f"{s:.1f} s" if s >= 1 else f"{s:.2f} s"


text(LEFT, 78, "How long does formatting MudBlazor take?", 44, 700, INK)
text(LEFT, 124, "Seconds on the command line, with Indentforge 0.2.0. Shorter is better.")
y = 158
for title, note, rows in panels:
    rule(y)
    y += 54
    out.append(f'<text x="{LEFT}" y="{y}" font-size="32" font-weight="700" fill="{INK}">{title}'
               f'<tspan dx="18" font-size="26" font-weight="500" fill="{MUTED}">{note}</tspan></text>')
    y += 24
    for name, ms in rows.items():
        s, ours = ms / 1000, name == "Indentforge"
        end = BAR + max(4, min(s, LIMIT) * SCALE)
        radius = min(6, (end - BAR) / 2)
        text(LEFT, y + 36, name, weight=700 if ours else 500, fill=INK if ours else MUTED)
        out.append(f'<path d="M{BAR} {y + 9}H{end - radius:.1f}q{radius:.1f} 0 {radius:.1f} {radius:.1f}'
                   f'V{y + 43 - radius:.1f}q0 {radius:.1f} {-radius:.1f} {radius:.1f}H{BAR}z" '
                   f'fill="{ACCENT if ours else GRAY}"/>')
        if s > LIMIT:  # cut the bar visibly instead of squeezing all others
            for x in (end - 70, end - 48):
                out.append(f'<path d="M{x} {y + 50}l16 -48" stroke="{PAPER}" stroke-width="9"/>')
        text(end + 16, y + 37, seconds(s), 32, 700, INK if ours else MUTED)
        y += 54
    y += 24
rule(y)
low, high = sorted(round(rows["ReSharper CleanupCode"] / 1000 / LIMIT) for rows in (first, again))
times_longer = f"{low}" if low == high else f"{low} to {high}"
text(LEFT, y + 46, f"ReSharper’s bars are cut off. They would be about {times_longer} times as long.", 26)
text(LEFT, y + 84, "dotnet format checks whitespace only and runs in folder mode, its faster mode here.", 26)
text(LEFT, y + 122, "Medians of fresh processes, 5 runs for C# and 7 for Razor. The tools apply different rules.", 26)
height = y + 154
svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" font-family="Inter">'
       f'<rect width="100%" height="100%" fill="{PAPER}"/>{"".join(out)}</svg>')
subprocess.run(["rsvg-convert", "-o", str(HERE.parent / "docs/benchmarks.png")],
               input=svg.encode(), check=True)
