class Runtree < Formula
  desc "Worktree-aware local stack orchestrator with PTY panes, proxy, and TUI"
  homepage "https://github.com/chandruscm/runtree"
  version "0.1.0-alpha.1"
  license "MIT"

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
        • In a repo that already has runtree.yaml: run `runtree init` (teammate onboarding) or `runtree wt setup --from-example && runtree start`
        • In a new repo: run `runtree init` to copy the AI setup prompt or scaffold runtree.yaml
        • Personal machine preferences (Proxyman, preferred DB client like TablePlus/DBeaver): ~/.runtree/config.yaml
        • Optional local HTTPS trust: run `runtree daemon tls trust`
    EOS
  end

  test do
    assert_match "runtree", shell_output("#{bin}/runtree --version")
  end
end
