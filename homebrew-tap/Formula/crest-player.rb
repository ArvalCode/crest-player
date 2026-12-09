class CrestPlayer < Formula
  desc "Terminal music player with YouTube streaming, synced lyrics, and ASCII video"
  homepage "https://github.com/ArvalCode/crest-player"
  url "https://github.com/ArvalCode/crest-player/archive/9111df73bafc9fb9746c7bf5c1532e85b2449cd2.tar.gz"
  version "0.1.0"
  sha256 "90487ff023c39552caaefe9a863321c9b0555a51fdd2921a2a5b82791da326ab"
  license "MIT"

  depends_on "rust" => :build
  depends_on "ffmpeg"
  depends_on "yt-dlp"

  def install
    system "cargo", "install", *std_cargo_args(path: ".")
  end

  test do
    assert_match "Crest Player #{version}", shell_output("#{bin}/crest-player --help")
  end
end