class Indentforge < Formula
  desc "Opinionated formatter for C#, Razor, MSBuild and web files"
  homepage "https://github.com/ReynkeDeVos/indentforge"
  version "0.4.1"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-macos-arm64.tar.gz"
      sha256 "d200fd7aeab029166fd4f421738ddc2d6840f318e0cc79c1bf368bb8df71d4df"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-macos-x64.tar.gz"
      sha256 "c864094babbae45076e17044e24f0c3f2831a2bc1e9b3d069c1e876299f9fb30"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-linux-arm64.tar.gz"
      sha256 "e126a7e9413838858a04aa29e845aac7332af7c70ee72fff6e8e954042b42bd5"
    end
    on_intel do
      url "https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-linux-x64.tar.gz"
      sha256 "ccc52dad369cd54008fa5372e280976f409098ab2fa7bf9e055f0260b57f56cb"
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
