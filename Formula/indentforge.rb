class Indentforge < Formula
  desc "Opinionated formatter for C#, Razor, MSBuild and web files"
  homepage "https://github.com/ReynkeDeVos/indentforge"
  version "0.3.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.3.0/indentforge-0.3.0-macos-arm64.tar.gz"
      sha256 "4002088b09008038b596e358da432a18cf08d9638e9a2b01fe21df0edf73cb65"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.3.0/indentforge-0.3.0-macos-x64.tar.gz"
      sha256 "748da2b234eceebb0df8087aba60c27bcd972003c1368610780c9b609a805b23"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.3.0/indentforge-0.3.0-linux-arm64.tar.gz"
      sha256 "b4c9d8a476964e8ab6d92898e37099a537110f8dda8cd1c9551f55c680afce4e"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.3.0/indentforge-0.3.0-linux-x64.tar.gz"
      sha256 "7c9807e3880184fa38259318434b226255029091a7438824e1ff8fe29cecc22a"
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
