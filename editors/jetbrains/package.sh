#!/bin/sh
# Usage: package.sh IDE_DIRECTORY BINARIES OUTPUT_DIRECTORY
# BINARIES holds linux-x64/razorforge, windows-x64/razorforge.exe and so on.
set -eu
ide=$(cd "$1" && pwd)
bin=$(cd "$2" && pwd)
out=$(cd "$3" && pwd)
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/RazorForge/lib" "$tmp/META-INF"
sed "s/@version@/$version/g" META-INF/plugin.xml > "$tmp/META-INF/plugin.xml"
cp ../../docs/icon.svg "$tmp/META-INF/pluginIcon.svg"
javac --release 21 -proc:none -cp "$ide/lib/*:$ide/lib/modules/*" -d "$tmp/classes" ./*.java
jar cf "$tmp/RazorForge/lib/razorforge.jar" -C "$tmp" META-INF -C "$tmp/classes" .
cp -r "$bin" "$tmp/RazorForge/bin"
# Files that went through GitHub's artifact storage have lost their permissions.
find "$tmp/RazorForge/bin" -name razorforge -exec chmod 755 {} +
cp ../../LICENSE "$tmp/RazorForge/"
if [ -f "$bin/../razorforge-NOTICES.txt" ]; then cp "$bin/../razorforge-NOTICES.txt" "$tmp/RazorForge/"; fi
file=$out/razorforge-jetbrains-$version.zip
rm -f "$file"
(cd "$tmp" && zip -qr "$file" RazorForge)
echo "$file"
