"""Time repeat runs on already formatted MudBlazor sources, with and without each tool's cache."""
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

RUNS = 5
PROJECT = ('<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0'
           '</TargetFramework></PropertyGroup></Project>')
JB = ["jb", "cleanupcode", "Sample.sln", "--no-build", "--profile=Built-in: Reformat Code"]
CSHARPIER = ["csharpier", "format", "--no-msbuild-check", "src"]
# dotnet format has no cache option, so it only has one mode.
commands = {
    "razorforge": {"no_cache": ["razorforge", "format", "src"],
                   "cache": ["razorforge", "format", "--cache", "cache/razorforge", "src"]},
    "csharpier": {"no_cache": [*CSHARPIER, "--no-cache"], "cache": CSHARPIER},
    "dotnet": {"no_cache": ["dotnet", "format", "whitespace", "Sample.csproj", "--no-restore"]},
    "dotnet-folder": {"no_cache": ["dotnet", "format", "whitespace", "--folder", "src"]},
    # ReSharper always writes caches. An emptied folder stands in for "no cache".
    "jetbrains": {"no_cache": [*JB, "--caches-home=empty"], "cache": [*JB, "--caches-home=cache"]},
}


def snapshot(folder):
    return {f: f.read_bytes() for f in folder.rglob("*.cs")}


def prepare(source, path):
    """Give one tool its own project, formatted until a pass changes nothing and the cache is full."""
    path.mkdir()
    (path / "cache").mkdir()
    (path / "Sample.csproj").write_text(PROJECT)
    for f in source.rglob("*.cs"):
        target = path / "src" / f.relative_to(source)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(f, target)
    # CSharpier keeps its cache in the user's data folder; use a private one.
    env = {**os.environ, "XDG_DATA_HOME": str(path / "cache")}

    def run(cmd):
        shutil.rmtree(path / "empty", ignore_errors=True)
        start = time.perf_counter_ns()
        subprocess.run(cmd, check=True, cwd=path, env=env, capture_output=True)
        return round((time.perf_counter_ns() - start) / 1e6, 3)

    if path.name in ("dotnet", "jetbrains"):
        run(["dotnet", "new", "sln", "--name", "Sample", "--format", "sln"])
        run(["dotnet", "sln", "Sample.sln", "add", "Sample.csproj"])
        run(["dotnet", "restore", "-p:NuGetAudit=false"])
    return run


def measure(source, tools):
    with tempfile.TemporaryDirectory() as work:
        runs, clean = {}, {}
        for tool in tools:
            path = Path(work) / tool
            runs[tool] = prepare(source, path)
            for _ in range(5):
                before = snapshot(path / "src")
                for cmd in commands[tool].values():
                    runs[tool](cmd)
                clean[tool] = snapshot(path / "src")
                if clean[tool] == before:
                    break
            else:
                raise RuntimeError(f"{tool} keeps changing its own output")
        jobs = [(tool, mode) for tool in tools for mode in commands[tool]]
        samples = {job: [] for job in jobs}
        for i in range(RUNS + 1):  # the first round warms up
            for tool, mode in jobs[::1 if i % 2 == 0 else -1]:
                ms = runs[tool](commands[tool][mode])
                assert snapshot(Path(work) / tool / "src") == clean[tool], tool
                print(tool, mode, i, ms, file=sys.stderr, flush=True)
                if i:
                    samples[tool, mode].append(ms)
        result = {tool: dict(files=len(clean[tool])) for tool in tools}
        for (tool, mode), times in samples.items():
            result[tool][mode] = dict(median_ms=statistics.median(times), samples_ms=times)
        return result


if __name__ == "__main__":
    root = Path(sys.argv[1]).resolve() / "src/MudBlazor"
    print(json.dumps(measure(root, sys.argv[2:] or list(commands)), indent=2))
