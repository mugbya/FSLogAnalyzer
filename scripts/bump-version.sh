#!/usr/bin/env bash
# 同步更新 fsLogAnalyzer 四处版本号：
#   ui/package.json
#   src-tauri/tauri.conf.json
#   src-tauri/Cargo.toml
#   ui/src/lib/version.ts（关于弹窗展示的版本常量）
# （src-tauri/Cargo.lock 会在下次构建时自动跟随 Cargo.toml）
#
# 用法:
#   ./scripts/bump-version.sh 1.1.0          # 指定版本号
#   ./scripts/bump-version.sh major|minor|patch   # 按语义化版本自增
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

PACKAGE_JSON="$REPO_ROOT/ui/package.json"
TAURI_CONF="$REPO_ROOT/src-tauri/tauri.conf.json"
CARGO_TOML="$REPO_ROOT/src-tauri/Cargo.toml"
VERSION_TS="$REPO_ROOT/ui/src/lib/version.ts"

NEW_VERSION="${1:-}"

if [[ -z "$NEW_VERSION" ]]; then
  echo "用法: $0 <新版本号 | major|minor|patch>" >&2
  echo "示例: $0 1.1.0   或   $0 minor" >&2
  exit 1
fi

CURRENT_VERSION=$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$PACKAGE_JSON")
if [[ -z "$CURRENT_VERSION" ]]; then
  echo "错误: 无法从 $PACKAGE_JSON 读取当前版本号" >&2
  exit 1
fi

# 按语义化版本自增
case "$NEW_VERSION" in
  major|minor|patch)
    IFS='.' read -r MAJOR MINOR PATCH <<< "$CURRENT_VERSION"
    case "$NEW_VERSION" in
      major) MAJOR=$((MAJOR + 1)); MINOR=0; PATCH=0 ;;
      minor) MINOR=$((MINOR + 1)); PATCH=0 ;;
      patch) PATCH=$((PATCH + 1)) ;;
    esac
    NEW_VERSION="$MAJOR.$MINOR.$PATCH"
    ;;
  *)
    if [[ ! "$NEW_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
      echo "错误: 版本号格式应为 x.y.z，或用 major|minor|patch 自增" >&2
      exit 1
    fi
    ;;
esac

if [[ "$NEW_VERSION" == "$CURRENT_VERSION" ]]; then
  echo "版本号没变（仍是 ${CURRENT_VERSION}），无需更新" >&2
  exit 1
fi

sed -i '' "s/\"version\": \"$CURRENT_VERSION\",/\"version\": \"$NEW_VERSION\",/" "$PACKAGE_JSON"
sed -i '' "s/\"version\": \"$CURRENT_VERSION\",/\"version\": \"$NEW_VERSION\",/" "$TAURI_CONF"
sed -i '' "s/^version = \"$CURRENT_VERSION\"$/version = \"$NEW_VERSION\"/" "$CARGO_TOML"
sed -i '' "s/^export const VERSION = '.*'$/export const VERSION = '$NEW_VERSION'/" "$VERSION_TS"

echo "版本号已更新: $CURRENT_VERSION -> $NEW_VERSION"
echo "  $PACKAGE_JSON"
echo "  $TAURI_CONF"
echo "  $CARGO_TOML"
echo "  $VERSION_TS"
echo "接下来: git commit -am \"feat:版本升到 $NEW_VERSION\" && git tag v$NEW_VERSION && git push origin main v$NEW_VERSION"
