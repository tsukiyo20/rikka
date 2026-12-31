cask "rikka" do
  version "1.3.0"
  sha256 "8ccaeaf593b6553bb28a0c52b4ddfc965035ab7cd1c6b7819c235a29874ac352"

  url "https://github.com/tsukiyolab/rikka/releases/download/v#{version}/Rikka-#{version}-macos-universal.dmg",
      verified: "github.com/tsukiyolab/rikka/"
  name "Rikka"
  desc "Share keyboard, mouse, clipboard, files, and LAN audio across Macs and Windows PCs"
  homepage "https://rikka.tsukiyooo.com/"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  depends_on macos: ">= :sonoma"

  app "Rikka.app"

  zap trash: [
    "~/Library/Application Support/com.rikka.app",
    "~/Library/Caches/com.rikka.app",
    "~/Library/Preferences/com.rikka.app.plist",
    "~/Library/Saved Application State/com.rikka.app.savedState",
  ]
end
