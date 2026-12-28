#!/bin/sh
# Usage: package.sh IDE_DIRECTORY BINARIES OUTPUT_DIRECTORY
# BINARIES holds linux-x64/indentforge, windows-x64/indentforge.exe and so on.
set -eu
ide=$(cd "$1" && pwd)
bin=$(cd "$2" && pwd)
out=$(cd "$3" && pwd)
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/Indentforge/lib" "$tmp/META-INF"
sed "s/@version@/$version/g" META-INF/plugin.xml > "$tmp/META-INF/plugin.xml"
cp ../../docs/icon.svg "$tmp/META-INF/pluginIcon.svg"
javac --release 21 -proc:none -cp "$ide/lib/*:$ide/lib/modules/*" -d "$tmp/classes" ./*.java
jar cf "$tmp/Indentforge/lib/indentforge.jar" -C "$tmp" META-INF -C "$tmp/classes" .
cp -r "$bin" "$tmp/Indentforge/bin"
# Files that went through GitHub's artifact storage have lost their permissions.
find "$tmp/Indentforge/bin" -name indentforge -exec chmod 755 {} +
cp ../../LICENSE "$tmp/Indentforge/"
if [ -f "$bin/../indentforge-NOTICES.txt" ]; then cp "$bin/../indentforge-NOTICES.txt" "$tmp/Indentforge/"; fi
file=$out/indentforge-jetbrains-$version.zip
rm -f "$file"
(cd "$tmp" && zip -qr "$file" Indentforge)
echo "$file"
