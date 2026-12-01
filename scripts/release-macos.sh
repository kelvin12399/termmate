#!/usr/bin/env bash
# 代敲发版脚本（macOS）
#
#   打签名包 → 生成 updater 产物（.app.tar.gz + .sig）→ 发 GitHub Release → 生成并上传 latest.json → 自检
#
# 用法：
#   scripts/release-macos.sh            # 会问一句确认
#   scripts/release-macos.sh --yes      # 不问，直接发
#
# 前提：
#   1. 版本号四处已改好：app/package.json、app/src-tauri/tauri.conf.json、
#      app/src-tauri/Cargo.toml、app/src-tauri/src/mcp.rs 的 SERVER_VERSION
#   2. 本机有签名私钥（不进仓库）：~/.daiqiao-updater/updater.key
#      —— 丢了就再也签不出能被旧版本接受的更新包，请自己备份
#   3. gh 已登录：gh auth status
#
# 两个踩过的坑（所以脚本写成现在这样）：
#   · 资产名不要带中文、也不要指望上传通道原样保留文件名 —— 一律用 ASCII 名，
#     而且 latest.json 里的下载地址要「上传后从 API 读回」再写，别自己拼。
#   · 最后一定自检：按清单里的地址真下载一次，和本地包比 sha256。地址写错的话，
#     App 的「检查更新」查得到新版本、点更新却下不动 —— 这一步就是拦这个。
set -euo pipefail

REPO="kelvin12399/termmate"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_DIR="$ROOT/app"
BUNDLE="$APP_DIR/src-tauri/target/release/bundle/macos"
KEY="${TAURI_SIGNING_PRIVATE_KEY:-$HOME/.daiqiao-updater/updater.key}"
SIGN_ID="Developer ID Application: shuangbin he (WDZ7982UB2)"
DIST_DIR="${DQ_DIST_DIR:-$(cd "$ROOT/.." && pwd)}"

say() { printf '\033[1;36m▸ %s\033[0m\n' "$*"; }
die() { printf '\033[1;31m✗ %s\033[0m\n' "$*" >&2; exit 1; }

[ -f "$KEY" ] || die "找不到签名私钥 $KEY（先跑 npx tauri signer generate -w $KEY）"
command -v gh >/dev/null || die "没装 gh（brew install gh）"
gh auth status >/dev/null 2>&1 || die "gh 没登录（gh auth login）"

PRODUCT="$(python3 -c 'import json;print(json.load(open("'"$APP_DIR"'/src-tauri/tauri.conf.json"))["productName"])')"
VERSION="$(python3 -c 'import json;print(json.load(open("'"$APP_DIR"'/src-tauri/tauri.conf.json"))["version"])')"
TAG="v$VERSION"
say "发 $PRODUCT $VERSION → $REPO"

if [ "${1:-}" != "--yes" ]; then
  read -r -p "确认发布 $TAG 到公开仓库 $REPO？[y/N] " ans
  [ "$ans" = "y" ] || die "已取消"
fi

say "1/6 打签名包（含 updater 产物）"
cd "$APP_DIR"
TAURI_SIGNING_PRIVATE_KEY="$KEY" \
  npm run tauri build -- --bundles app --config '{"bundle":{"createUpdaterArtifacts":true}}'

APP="$BUNDLE/$PRODUCT.app"
TARBALL="$BUNDLE/$PRODUCT.app.tar.gz"
SIG="$TARBALL.sig"
LATEST="$BUNDLE/latest.json"
[ -d "$APP" ] || die "没打出 $APP"
[ -f "$TARBALL" ] && [ -f "$SIG" ] || die "缺 updater 产物（.app.tar.gz / .sig）"

say "2/6 校验签名"
codesign --verify --deep --strict "$APP"

say "3/6 打 DMG 并签名"
DMG="$DIST_DIR/${PRODUCT}-$VERSION.dmg"
STAGE="$(mktemp -d)"
ditto "$APP" "$STAGE/$PRODUCT.app"
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
hdiutil create -volname "$PRODUCT" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
codesign --force --sign "$SIGN_ID" --timestamp "$DMG"
hdiutil verify "$DMG" >/dev/null
rm -rf "$STAGE"

say "4/6 发 GitHub Release（资产一律 ASCII 名）"
UP="$(mktemp -d)"
cp "$TARBALL" "$UP/termmate.app.tar.gz"
cp "$SIG" "$UP/termmate.app.tar.gz.sig"
cp "$DMG" "$UP/termmate-$VERSION.dmg"
gh release create "$TAG" --repo "$REPO" --title "$PRODUCT $VERSION" --generate-notes \
  "$UP/termmate-$VERSION.dmg" "$UP/termmate.app.tar.gz" "$UP/termmate.app.tar.gz.sig"
rm -rf "$UP"

say "5/6 按 API 读回的真实地址生成并上传 latest.json"
TAR_URL="$(gh api "repos/$REPO/releases/tags/$TAG" \
  --jq '.assets[] | select(.name | endswith(".app.tar.gz")) | .browser_download_url' | head -1)"
[ -n "$TAR_URL" ] || die "没能从 $TAG 读到 .app.tar.gz 的下载地址"
echo "  包体地址：$TAR_URL"
python3 - "$LATEST" "$VERSION" "$TAR_URL" "$SIG" <<'PY'
import json, sys, datetime
latest, version, url, sig_path = sys.argv[1:5]
sig = open(sig_path, encoding="utf-8").read().strip()
doc = {
    "version": version,
    "notes": "",
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {"darwin-aarch64": {"signature": sig, "url": url}},
}
json.dump(doc, open(latest, "w", encoding="utf-8"), ensure_ascii=False, indent=2)
print(json.dumps(doc, ensure_ascii=False, indent=2))
PY
gh release upload "$TAG" --repo "$REPO" --clobber "$LATEST" >/dev/null

say "6/6 自检：按清单里的地址真下载一次，和本地包比 sha256"
sleep 3
MANIFEST_URL="https://github.com/$REPO/releases/latest/download/latest.json"
curl -sSL --max-time 30 "$MANIFEST_URL?cb=$RANDOM" -o /tmp/dq-release-check.json \
  || die "清单下载失败：$MANIFEST_URL"
python3 - /tmp/dq-release-check.json "$TARBALL" <<'PY'
import json, sys, hashlib, urllib.request
doc = json.load(open(sys.argv[1], encoding="utf-8-sig"))
plat = doc["platforms"]["darwin-aarch64"]
local = hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest()
with urllib.request.urlopen(plat["url"], timeout=120) as r:
    if r.status != 200:
        sys.exit(f"✗ 清单里的地址下载失败：HTTP {r.status} {plat['url']}")
    remote = hashlib.sha256(r.read()).hexdigest()
print("  清单版本：", doc["version"])
print("  本地 sha256：", local)
print("  远端 sha256：", remote)
if local != remote:
    sys.exit("✗ 清单里的地址下到的不是本次的包（地址写错了）")
print("✓ 更新源可用：清单版本正确、地址能下、内容一致")
PY

printf '\n%s\n' "完成：https://github.com/$REPO/releases/tag/$TAG"
printf '%s\n' "DMG: $DMG"
