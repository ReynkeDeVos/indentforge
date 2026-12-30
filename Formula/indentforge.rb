class Indentforge < Formula
  desc "Opinionated formatter for C#, Razor, MSBuild and web files"
  homepage "https://github.com/ReynkeDeVos/indentforge"
  version "0.4.2"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.2/indentforge-0.4.2-macos-arm64.tar.gz"
      sha256 "f6411c8373828448317208112a3f2ea16e2e6ccc3322be9e1a0e5eba43814b6b"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.2/indentforge-0.4.2-macos-x64.tar.gz"
      sha256 "8fa92fae6d8c35082817da17355519883cbae0184f918ac0239c135a879fa936"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.2/indentforge-0.4.2-linux-arm64.tar.gz"
      sha256 "fc4128d85f24f4817ae2688b886c37edc060f20663d4ec9b458be89987d3cf90"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.2/indentforge-0.4.2-linux-x64.tar.gz"
      sha256 "78120fa344a5449fd330f1f777a16ad889c7046602427bc596ac12e09bd59ebd"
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
