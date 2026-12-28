#!/bin/sh
# Point the Homebrew formula at a published release: packaging/formula.sh 0.3.0
set -eu
cd "$(dirname "$0")/.."
version=$1
url=https://github.com/ReynkeDeVos/indentforge/releases/download/v$version
sums=$(curl -fsSL "${INDENTFORGE_DOWNLOADS:-$url}/SHA256SUMS")

download() {
  file=indentforge-$version-$1.tar.gz
  sum=$(echo "$sums" | awk -v file="$file" '$2 == file { print $1 }')
  test -n "$sum"
  printf '      url "%s"\n      sha256 "%s"' "$url/$file" "$sum"
}

# Assigned here because a failure inside the text below would go unnoticed.
macos_arm64=$(download macos-arm64)
macos_x64=$(download macos-x64)
linux_arm64=$(download linux-arm64)
linux_x64=$(download linux-x64)

cat > Formula/indentforge.rb <<RUBY
class Indentforge < Formula
  desc "Opinionated formatter for C#, Razor, MSBuild and web files"
  homepage "https://github.com/ReynkeDeVos/indentforge"
  version "$version"
  license "MIT"

  on_macos do
    on_arm do
$macos_arm64
    end
    on_intel do
$macos_x64
    end
  end

  on_linux do
    on_arm do
$linux_arm64
    end
    on_intel do
$linux_x64
    end
  end

  def install
    bin.install "indentforge", "editors/helix/indentforge-helix"
    doc.install "indentforge-NOTICES.txt"
  end

  test do
    assert_match "indentforge #{version}", shell_output("#{bin}/indentforge --version")
    assert_equal "class A\n{\n    int x;\n}\n", pipe_output("#{bin}/indentforge --stdin-filepath A.cs", "class A{int x;}", 0)
  end
end
RUBY
