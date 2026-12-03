cask "zydra" do
  version "0.1.0"
  sha256 :no_check

  url "https://github.com/zydra-dev/zydra/releases/download/v#{version}/Zydra-#{version}-arm64.dmg"
  name "Zydra"
  desc "Clean-room native Android 14 runtime and multi-instance control plane for Apple Silicon"
  homepage "https://github.com/zydra-dev/zydra"

  depends_on arch: :arm64
  depends_on macos: ">= :tahoe"

  app "Zydra.app"
  binary "#{appdir}/Zydra.app/Contents/Helpers/zydra"
  binary "#{appdir}/Zydra.app/Contents/Helpers/zydrad"
  binary "#{appdir}/Zydra.app/Contents/Helpers/zydra-worker"

  zap trash: [
    "~/.zydra",
    "~/Library/Application Support/Zydra",
    "~/Library/Logs/Zydra",
  ]
end
