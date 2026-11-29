#!/bin/sh
# Rebuilds the sample outputs in samples/ from a synthetic home folder, so no
# real paths or account names end up in the repository.
# Usage: cargo build --release && sh samples/generate.sh
set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
bin="$repo/target/release/what-i-am-storing"
out="$repo/samples"
demo=/tmp/demo-home

blob() { # path size-in-MiB age-in-days
  mkdir -p "$(dirname "$1")"
  head -c "$(($2 * 1048576))" /dev/zero > "$1"
  touch -t "$(date -v-"$3"d +%Y%m%d%H%M)" "$1"
}

rm -rf "$demo" "$out/reports" "$out/cli"
mkdir -p "$out/cli"

blob "$demo/Projects/shop-web/node_modules/react-dom/cjs/react-dom.js" 24 210
blob "$demo/Projects/shop-web/node_modules/typescript/lib/tsc.js" 18 210
blob "$demo/Projects/shop-web/.next/cache/webpack/client.pack" 9 200
blob "$demo/Projects/shop-web/src/app.tsx" 1 30
blob "$demo/Projects/cli-tool/target/release/deps/libcore.rlib" 21 120
blob "$demo/Projects/cli-tool/Cargo.toml" 1 120
blob "$demo/.npm/_cacache/content-v2/sha512/aa" 14 60
blob "$demo/Library/Caches/com.example.Browser/Cache_Data/f_000001" 26 2
blob "$demo/Library/Caches/Homebrew/downloads/node.bottle.tar.gz" 11 150
blob "$demo/Library/Caches/pip/http/wheel.bin" 6 300
blob "$demo/Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw" 48 5
blob "$demo/Library/Developer/Xcode/DerivedData/ShopApp-abc/Build/app.o" 17 95
blob "$demo/Library/Developer/CoreSimulator/Devices/1A2B/data/disk.img" 22 400
blob "$demo/Documents/Archive/trip-2019.mov" 35 700
blob "$demo/Downloads/Installer-2.4.dmg" 19 380
blob "$demo/Documents/taxes-2025.pdf" 2 40
blob "$demo/.ssh/id_demo" 1 500
mkdir -p "$demo/Library/Mobile Documents/com~apple~CloudDocs" \
  "$demo/Library/CloudStorage/GoogleDrive-demo@example.com" \
  "$demo/Library/CloudStorage/Dropbox"

cd "$out"
"$bin" scan "$demo" --folder-depth 2 --save --reports-dir reports > /dev/null 2>&1
sleep 1
# Simulate cleanup: remove node_modules and Xcode DerivedData, then rescan.
rm -rf "$demo/Projects/shop-web/node_modules" "$demo/Library/Developer/Xcode/DerivedData"
"$bin" scan "$demo" --folder-depth 2 --save --reports-dir reports > cli/scan.txt 2> cli/saved.tmp
cat cli/saved.tmp >> cli/scan.txt && rm cli/saved.tmp
"$bin" scan "$demo" --folder-depth 2 --details --limit 8 > cli/scan-details.txt 2>&1
"$bin" scan "$demo" --folder-depth 2 --limit 3 --output json > cli/scan.json
"$bin" history --reports-dir reports > cli/history.txt 2>&1
"$bin" cloud scan --home "$demo" > cli/cloud-scan.txt 2>&1
"$bin" cloud scan --home "$demo" --output html > reports/cloud.html
chmod 644 reports/*
echo "Samples written to $out"
