#!/usr/bin/env bash
# Conime 形式化验证统一入口 (macOS / Linux)
# 用法:
#   ./scripts/verify_formal.sh
#   ./scripts/verify_formal.sh --strict
#   ./scripts/verify_formal.sh --only verus
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FORMAL_DIR="$ROOT/formal"
RUST_DIR="$ROOT/rust"

STRICT=0
ONLY="all"

while [ $# -gt 0 ]; do
  case "$1" in
    --strict)
      STRICT=1
      shift
      ;;
    --only)
      if [ $# -lt 2 ]; then
        echo "[verify_formal] --only 需要参数: verus|quint" >&2
        exit 2
      fi
      ONLY="$2"
      shift 2
      ;;
    all|verus|quint)
      ONLY="$1"
      shift
      ;;
    -h|--help)
      echo "用法: $0 [--strict] [--only verus|quint]"
      exit 0
      ;;
    *)
      echo "[verify_formal] 未知参数: $1" >&2
      exit 2
      ;;
  esac
done

if [ "$ONLY" != "all" ] && [ "$ONLY" != "verus" ] && [ "$ONLY" != "quint" ]; then
  echo "[verify_formal] 无效的 --only 值: $ONLY (可选: verus|quint)" >&2
  exit 2
fi

info() { echo "[verify_formal] $*"; }
warn() { echo "[verify_formal] WARN: $*" >&2; }
ok()   { echo "[verify_formal] OK: $*"; }

show_install_guide() {
  if [ "$1" = "verus" ]; then
    warn "verus 未安装或不在 PATH 中。"
    echo "  安装指引:"
    echo "    1. 从 https://github.com/verus-lang/verus/releases 下载对应平台 release"
    echo "    2. 解压后将 verus 可执行文件所在目录加入 PATH"
    echo "    3. 运行 verus --version 确认可用"
  elif [ "$1" = "quint" ]; then
    warn "quint 未安装或不在 PATH 中。"
    echo "  安装指引:"
    echo "    1. 安装 Node.js 18+"
    echo "    2. 运行 npm install -g @informalsystems/quint"
    echo "    3. 运行 quint --version 确认可用"
  fi
}

MISSING=""
FAILED=0

if [ "$ONLY" = "all" ] || [ "$ONLY" = "verus" ]; then
  VERUS_BIN="$(command -v verus 2>/dev/null || true)"
  if [ -z "$VERUS_BIN" ]; then
    show_install_guide verus
    MISSING="$MISSING verus"
  else
    info "检测到 verus: $VERUS_BIN"
    COUNT=0
    if [ -d "$RUST_DIR" ]; then
      while IFS= read -r file; do
        [ -z "$file" ] && continue
        COUNT=$((COUNT + 1))
        rel="${file#$ROOT/}"
        info "verus: $rel"
        if ! "$VERUS_BIN" --crate-type=lib "$file"; then
          warn "Verus 验证失败: $rel"
          FAILED=1
        fi
      done < <(find "$RUST_DIR" -type f -path '*/src/verified/*' -name '*.rs' | sort)
    fi
    if [ "$COUNT" -eq 0 ]; then
      info "尚未发现 rust/*/src/verified/**/*.rs，跳过 Verus 检查。"
    elif [ "$FAILED" -eq 0 ]; then
      ok "Verus 检查通过 ($COUNT 个文件)。"
    fi
  fi
fi

if [ "$ONLY" = "all" ] || [ "$ONLY" = "quint" ]; then
  QUINT_BIN="$(command -v quint 2>/dev/null || true)"
  if [ -z "$QUINT_BIN" ]; then
    show_install_guide quint
    MISSING="$MISSING quint"
  else
    info "检测到 quint: $QUINT_BIN"
    COUNT=0
    if [ -d "$FORMAL_DIR" ]; then
      while IFS= read -r spec; do
        [ -z "$spec" ] && continue
        COUNT=$((COUNT + 1))
        info "quint verify: formal/$(basename "$spec")"
        if ! "$QUINT_BIN" verify "$spec"; then
          warn "Quint 验证失败: formal/$(basename "$spec")"
          FAILED=1
        fi
      done < <(find "$FORMAL_DIR" -maxdepth 1 -type f -name '*.qnt' | sort)
    fi
    if [ "$COUNT" -eq 0 ]; then
      info "formal/ 下尚未发现 *.qnt 规约，跳过 Quint 检查。"
    elif [ "$FAILED" -eq 0 ]; then
      ok "Quint 检查通过 ($COUNT 个规约)。"
    fi
  fi
fi

if [ -n "$MISSING" ]; then
  warn "缺少工具:$MISSING。已跳过对应验证，不影响 build.cmd/build.sh。"
  if [ "$STRICT" -eq 1 ]; then
    exit 1
  fi
  exit 0
fi

if [ "$FAILED" -ne 0 ]; then
  exit 1
fi

ok "形式化验证完成。"
exit 0
