// Usage: node package.js BINARIES OUTPUT_DIRECTORY
// BINARIES holds linux-x64/razorforge, windows-x64/razorforge.exe and so on. Writes one VSIX per platform found.
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile, spawnSync } = require("node:child_process");
const { promisify } = require("node:util");

// The Linux binaries are static, so Alpine containers get the same ones.
const targets = {
  "linux-x64": ["linux-x64", "linux-x64"],
  "linux-arm64": ["linux-arm64", "linux-arm64"],
  "alpine-x64": ["alpine-x64", "linux-x64"],
  "alpine-arm64": ["alpine-arm64", "linux-arm64"],
  "macos-x64": ["darwin-x64", "macos-x64"],
  "macos-arm64": ["darwin-arm64", "macos-arm64"],
  "windows-x64": ["win32-x64", "windows-x64"],
  "windows-arm64": ["win32-arm64", "windows-arm64"],
};
const [binaries, output] = process.argv.slice(2).map((directory) => path.resolve(directory));
const root = path.join(__dirname, "../..");
const version =
  fs.readFileSync(path.join(root, "Cargo.toml"), "utf8").match(/^version = "(.+)"/m)[1];
const vsce = [
  "@vscode/vsce@4.1.1",
  "package",
  version,
  "--no-update-package-json",
  "--no-git-tag-version",
  "--no-dependencies",
];
const aube = spawnSync("aube", ["--version"]).status === 0;

async function build(platform, target, source) {
  const stage = fs.mkdtempSync(path.join(os.tmpdir(), "razorforge-vsix-"));
  try {
    for (const file of ["extension.js", "package.json", "README.md"])
      fs.copyFileSync(path.join(__dirname, file), path.join(stage, file));
    fs.copyFileSync(path.join(root, "LICENSE"), path.join(stage, "LICENSE"));
    fs.copyFileSync(path.join(root, "docs/icon.png"), path.join(stage, "icon.png"));
    fs.cpSync(path.join(binaries, source), path.join(stage, "bin"), { recursive: true });
    const notices = path.join(binaries, "../razorforge-NOTICES.txt");
    if (fs.existsSync(notices)) fs.copyFileSync(notices, path.join(stage, "bin/razorforge-NOTICES.txt"));
    const file = path.join(output, `razorforge-${version}-${platform}.vsix`);
    await promisify(execFile)(
      aube ? "aube" : "npx",
      [...(aube ? ["dlx"] : ["--yes"]), ...vsce, "--target", target, "--out", file],
      { cwd: stage },
    );
    console.log(file);
  } finally {
    fs.rmSync(stage, { recursive: true });
  }
}

const jobs = Object.entries(targets).filter(([, [, source]]) => fs.existsSync(path.join(binaries, source)));
(async () => {
  // The first one downloads vsce, the others reuse it.
  const [first, ...rest] = jobs;
  await build(first[0], ...first[1]);
  await Promise.all(rest.map(([platform, [target, source]]) => build(platform, target, source)));
})().catch((error) => {
  console.error(error.stderr || error);
  process.exitCode = 1;
});
