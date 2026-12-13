#!/usr/bin/env bash
# 以隔离的桌面设置启动 Notree，只使用内置的 Adwaita Light / Dark 主题。
# 用法：scripts/run-default-theme.sh [light|dark] [工作区路径]
set -euo pipefail

usage() {
    echo "用法：$0 [light|dark] [工作区路径]" >&2
    exit 2
}

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
scheme="${1:-light}"
workspace="${2:-$repo_root}"

case "$scheme" in
    light)
        gtk_theme="Adwaita"
        adw_scheme="prefer-light"
        ;;
    dark)
        gtk_theme="Adwaita:dark"
        adw_scheme="prefer-dark"
        ;;
    -h|--help)
        usage
        ;;
    *)
        usage
        ;;
esac

if [[ ! -d "$workspace" ]]; then
    echo "工作区不是目录：$workspace" >&2
    exit 1
fi

tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/notree-default-theme.XXXXXX")"
trap 'rm -rf "$tmp_dir"' EXIT

for dir in config data cache state; do
    mkdir -p "$tmp_dir/$dir"
done

cd "$repo_root"
env \
    GSETTINGS_BACKEND=memory \
    XDG_CONFIG_HOME="$tmp_dir/config" \
    XDG_DATA_HOME="$tmp_dir/data" \
    XDG_CACHE_HOME="$tmp_dir/cache" \
    XDG_STATE_HOME="$tmp_dir/state" \
    GTK_USE_PORTAL=0 \
    GTK_THEME="$gtk_theme" \
    ADW_DEBUG_COLOR_SCHEME="$adw_scheme" \
    NO_AT_BRIDGE=1 \
    cargo run -p notree-app -- "$workspace"
