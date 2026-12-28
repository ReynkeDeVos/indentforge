class Razorforge < Formula
  desc "Opinionated formatter for C#, Razor, MSBuild and web files"
  homepage "https://github.com/ReynkeDeVos/razorforge"
  version "0.2.0"

  if OS.linux? && Hardware::CPU.intel?
    url "https://github.com/ReynkeDeVos/razorforge/releases/download/v0.2.0/razorforge-0.2.0-linux-x64.tar.gz"
    sha256 "f14c1327d6c6d1339ed4d3c84d2c77bb0e869ba3b7f627b078b4a29321ac77ae"
  else
    url "https://github.com/ReynkeDeVos/razorforge/archive/refs/tags/v0.2.0.tar.gz"
    sha256 "3556833ddc9f2f152acfb091e2d61018f14cbc828928a74b7891de5090a63205"
    depends_on "rust" => :build
  end

  def install
    if File.file?("razorforge")
      bin.install "razorforge"
      doc.install "razorforge-NOTICES.txt"
    else
      system "cargo", "install", *std_cargo_args
    end
    bin.install "editors/helix/razorforge-helix"
  end

  test do
    assert_match "razorforge #{version}", shell_output("#{bin}/razorforge --version")
    assert_equal "class A\n{\n    int x;\n}\n", pipe_output("#{bin}/razorforge --stdin-filepath A.cs", "class A{int x;}", 0)
  end
end
