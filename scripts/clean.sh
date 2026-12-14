#!/usr/bin/env bash
# 一键清理运行/编译产物，释放磁盘空间
# 用法:
#   ./scripts/clean.sh            清理项目内的编译产物 (target、node_modules、dist、gen)
#   ./scripts/clean.sh --caches   额外清理全局缓存 (cargo registry、npm cache)
#   ./scripts/clean.sh --dry-run  只显示会删除什么，不真正删除
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

DRY_RUN=false
CLEAN_CACHES=false
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=true ;;
    --caches)  CLEAN_CACHES=true ;;
    -h|--help) grep '^#' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "未知参数: $arg (可用 --caches / --dry-run / --help)"; exit 1 ;;
  esac
done

targets=(
  "$ROOT/target"                 # 根目录 Cargo 编译产物
  "$ROOT/src-tauri/target"       # Tauri/Rust 编译产物
  "$ROOT/src-tauri/gen"          # Tauri 生成文件
  "$ROOT/ui/node_modules"        # 前端依赖
  "$ROOT/ui/dist"                # 前端构建产物
)

if $CLEAN_CACHES; then
  targets+=(
    "$HOME/.cargo/registry/src"  # cargo 下载并解压的源码缓存
    "$HOME/.cargo/registry/cache"
    "$HOME/.npm"                 # npm 下载缓存
  )
fi

total=0
echo "将要清理:"
for t in "${targets[@]}"; do
  if [ -d "$t" ]; then
    size=$(du -sk "$t" 2>/dev/null | cut -f1)
    total=$((total + size))
    printf "  %-8s %s\n" "$(numfmt --to=iec --suffix=B ${size}K 2>/dev/null || echo "${size}K")" "$t"
  fi
done

if [ "$total" -eq 0 ]; then
  echo "没有可清理的内容，环境已经是干净的。"
  exit 0
fi

if $DRY_RUN; then
  echo "(dry-run 模式，未实际删除)"
  exit 0
fi

for t in "${targets[@]}"; do
  [ -d "$t" ] && rm -rf "$t" && echo "已删除 $t"
done

echo "清理完成，释放约 $(numfmt --to=iec --suffix=B $((total * 1024)) 2>/dev/null || echo "$((total / 1024))MB") 磁盘空间。"
echo "提示: 下次开发前需要重新执行 'npm install' 和 cargo 首次编译。"
