class Runtree < Formula
  desc "Worktree-aware local stack orchestrator with PTY panes, proxy, and TUI"
  homepage "https://github.com/chandruscm/runtree"
  version "0.1.0-alpha.3"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/chandruscm/runtree/releases/download/v#{version}/runtree-v#{version}-aarch64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_DARWIN_ARM64_SHA256"
    end
    on_intel do
      url "https://github.com/chandruscm/runtree/releases/download/v#{version}/runtree-v#{version}-x86_64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_DARWIN_X64_SHA256"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/chandruscm/runtree/releases/download/v#{version}/runtree-v#{version}-aarch64-unknown-linux-musl.tar.gz"
      sha256 "REPLACE_WITH_LINUX_ARM64_SHA256"
    end
    on_intel do
      url "https://github.com/chandruscm/runtree/releases/download/v#{version}/runtree-v#{version}-x86_64-unknown-linux-musl.tar.gz"
      sha256 "REPLACE_WITH_LINUX_X64_SHA256"
    end
  end

  def install
    bin.install "runtree"
    generate_completions_from_executable(bin/"runtree", "completion")
  end

  def caveats
    <<~EOS
      Quick start:
        • Run `runtree init` to choose a repository or personal config
        • Check active configuration files with `runtree inspect config --paths`
        • Optional local HTTPS trust: run `runtree daemon tls trust`
    EOS
  end

  test do
    assert_match "runtree", shell_output("#{bin}/runtree --version")
  end
end
