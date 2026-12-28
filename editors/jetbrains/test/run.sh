#!/bin/sh
# Usage: test/run.sh IDE_DIRECTORY PLUGIN_ZIP. Runs format on save in a headless IntelliJ IDEA with its
# own settings. Rider has the same save actions, but needs a license even without a window.
set -eu
ide=$(cd "$1" && pwd)
zip=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/plugins/test/lib" "$tmp/project" "$tmp/home"
unzip -q "$zip" -d "$tmp/plugins"
javac --release 21 -proc:none -cp "$ide/lib/*:$ide/lib/modules/*" -d "$tmp/classes" Starter.java
jar cf "$tmp/plugins/test/lib/test.jar" META-INF -C "$tmp/classes" .
for dir in config system plugins log; do echo "idea.$dir.path=$tmp/$dir"; done > "$tmp/idea.properties"
echo idea.trust.all.projects=true >> "$tmp/idea.properties"
export IDEA_PROPERTIES="$tmp/idea.properties"
# Without a display and with its own home, a test can never open a window or touch real settings.
unset DISPLAY WAYLAND_DISPLAY
export HOME="$tmp/home" JAVA_TOOL_OPTIONS="-Djava.awt.headless=true -Duser.home=$tmp/home"
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
timeout 180 "$ide/bin/idea.sh" indentforge-test "$tmp/project" > "$tmp/output" 2>&1 || true
grep -q 'INDENTFORGE TEST PASSED' "$tmp/output" || { tail -60 "$tmp/output"; grep -v STDOUT "$tmp/log/idea.log" | grep -A25 -E "SEVERE|WARN" | cut -c1-220 | tail -80; exit 1; }
echo 'Format on save works.'
