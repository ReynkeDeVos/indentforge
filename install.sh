#!/bin/sh
# Install one release into user-owned paths. Never replace an editor config.
set -eu
version=0.4.0
base=${INDENTFORGE_DOWNLOADS:-https://github.com/ReynkeDeVos/indentforge/releases/download/v$version}
config=${XDG_CONFIG_HOME:-"$HOME/.config"}
dir=${XDG_DATA_HOME:-"$HOME/.local/share"}/indentforge/$version
case "${1:-}" in
  nvim) dest="$config/${NVIM_APPNAME:-nvim}/plugin/indentforge.lua"; src=neovim/indentforge.lua ;;
  lazyvim) dest="$config/${NVIM_APPNAME:-nvim}/lua/plugins/indentforge.lua"; src=lazyvim/indentforge.lua ;;
  helix) dest="$config/helix/languages.toml"; src=helix/languages.toml ;;
  zed) dest="$config/zed/settings.json"; src=zed/settings.json ;;
  cli|vscode) ;;
  *) echo 'Usage: sh install.sh cli|vscode|nvim|lazyvim|helix|zed' >&2; exit 2 ;;
esac
case "$(uname -sm)" in
  'Linux x86_64') platform=linux-x64 ;;
  'Linux aarch64') platform=linux-arm64 ;;
  'Darwin x86_64') platform=macos-x64 ;;
  'Darwin arm64') platform=macos-arm64 ;;
  *) echo 'There is no download for this system. See the README for source builds.' >&2; exit 1 ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
asset=indentforge-$version-$platform.tar.gz
if [ "$1" = vscode ]; then asset=indentforge-$version-$platform.vsix; fi
curl -fsSL "$base/$asset" -o "$asset"
curl -fsSL "$base/SHA256SUMS" | awk -v file="$asset" '$2 == file' > sum
test -s sum
if command -v sha256sum >/dev/null; then sha256sum -c sum; else shasum -a 256 -c sum; fi
if [ "$1" = vscode ]; then
  code --install-extension "$tmp/$asset"
  exit
fi
tar -xzf "$asset"
./indentforge --version
if [ "$1" = cli ]; then
  mkdir -p "$HOME/.local/bin"
  install -m755 indentforge "$HOME/.local/bin/indentforge"
  echo "Installed $HOME/.local/bin/indentforge. Make sure ~/.local/bin is on PATH."
  exit
fi
# The path is embedded in a double-quoted Lua, TOML or JSON string.
case "$dir" in
  /*) ;;
  *) echo 'Use an absolute XDG_DATA_HOME.' >&2; exit 1 ;;
esac
case "$dir" in *[!a-zA-Z0-9_./' '-]*) echo 'Use a simple XDG_DATA_HOME path.' >&2; exit 1 ;; esac
mkdir -p "$dir"
install -m755 indentforge "$dir/indentforge"
command=indentforge
if [ "$1" = helix ]; then
  command=indentforge-helix
  install -m755 editors/helix/indentforge-helix "$dir/$command"
fi
mkdir -p "$(dirname "$dest")"
sed "/command/s@\"$command\"@\"$dir/$command\"@g" "editors/$src" > snippet
if [ -f "$dest" ] && cmp -s snippet "$dest"; then
  echo "Already set up in $dest"
elif [ -e "$dest" ] || [ -L "$dest" ]; then
  install -m644 snippet "$dir/$1.snippet"
  echo "Kept $dest unchanged. Merge $dir/$1.snippet into it, then restart your editor."
else
  (set -C; cat snippet > "$dest")
  echo "Created $dest. Restart your editor."
fi
