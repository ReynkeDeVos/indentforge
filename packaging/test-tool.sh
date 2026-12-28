#!/bin/sh
# Usage: test-tool.sh PACKAGES [SDK]. Installs the .NET tool from a directory of packages with the
# newest installed SDK of that .NET version, and checks exit codes, stdin and pinning.
set -eu
packages=$1
if command -v cygpath >/dev/null; then packages=$(cygpath -w "$packages"); fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
export NUGET_PACKAGES="$work/cache" DOTNET_CLI_HOME="$work/home" DOTNET_NOLOGO=1
if command -v cygpath >/dev/null; then NUGET_PACKAGES=$(cygpath -w "$work/cache"); fi
if [ -n "${2:-}" ]; then
  echo "{\"sdk\": {\"version\": \"$2\", \"rollForward\": \"latestFeature\"}}" > global.json
fi
dotnet --version
cat > nuget.config <<XML
<configuration>
  <packageSources>
    <clear />
    <add key="built" value="$packages" />
  </packageSources>
</configuration>
XML

try() {
  "$@" --version
  test "$(printf 'class Ä{string s="λ";}' | "$@" --stdin-filepath 'A b.cs' | tr -d '\r')" = "$(printf 'class Ä\n{\n    string s = "λ";\n}')"
  mkdir -p "code dir"
  printf 'class A{int x;}' > "code dir/A.cs"
  code=0; "$@" check "code dir" || code=$?
  test $code = 1
  "$@" format "code dir"
  "$@" check "code dir"
  printf 'class A{' > "code dir/B.cs"
  code=0; "$@" check "code dir" || code=$?
  test $code = 2
  rm -r "code dir"
}

dotnet tool install --tool-path tools Indentforge
tool=./tools/indentforge
if [ -f "$tool.cmd" ]; then tool=$tool.cmd; fi
try "$tool"
dotnet new tool-manifest
dotnet tool install Indentforge
try dotnet indentforge
echo "The .NET tool works."
