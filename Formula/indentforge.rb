class Indentforge < Formula
  desc "Opinionated formatter for C#, Razor, MSBuild and web files"
  homepage "https://github.com/ReynkeDeVos/indentforge"
  version "0.4.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.0/indentforge-0.4.0-macos-arm64.tar.gz"
      sha256 "ce0554e7c6a9c8d9fd804d07f6734588fc53f7af1c5d5918a2f6c6c3b4e348f5"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.0/indentforge-0.4.0-macos-x64.tar.gz"
      sha256 "cacbdae53c28003751dbc01845723b037531a5877b3a444f1d8bb8d88f7dd066"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.0/indentforge-0.4.0-linux-arm64.tar.gz"
      sha256 "8da13b1be3a9406da4a13a873dbf0dd48bdefadca2c3178bccfa35f0a4b04595"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.0/indentforge-0.4.0-linux-x64.tar.gz"
      sha256 "1562635b561f942df89c6fa7ebf9958d98a184acc5fc56f855c5fe02080ca3b0"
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
