class Ting < Formula
  desc "Terminal ping monitor with live latency bars and packet statistics"
  homepage "https://github.com/edsiper/ting"
  url "https://github.com/edsiper/ting/archive/ebc4a849532c1de29667348b23aea1b2c10c55ef.tar.gz"
  version "0.1.0"
  sha256 "c16781fbc0afdd46b786f2b6868a8698977955fc07ab19a32a4131667cae42b2"
  license "Apache-2.0"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args
  end

  test do
    assert_match "ting #{version}", shell_output("#{bin}/ting --version")
    assert_match "1 received, 0% packet loss", shell_output("#{bin}/ting -4 -c 1 -W 2 127.0.0.1")
  end
end
