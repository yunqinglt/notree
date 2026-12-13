#!/usr/bin/env bash
# 以隔离的桌面设置启动 Notree，只使用 Libadwaita 内置的 Adwaita Light / Dark。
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
        adw_scheme="prefer-light"
        ;;
    dark)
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

# 不要设置 GTK_THEME：那会绕过 Libadwaita 的 Adwaita 样式，并可能命中
# 系统里的旧版 GTK2/GTK3 主题。这里只通过 GSettings/ADW 调试变量选择配色，
# 并明确使用 Adwaita 图标主题，保证隔离环境里图标完整。
mkdir -p "$tmp_dir/config/gtk-4.0"
cat > "$tmp_dir/config/gtk-4.0/settings.ini" <<'EOF'
[Settings]
gtk-icon-theme-name=Adwaita
gtk-cursor-theme-name=Adwaita
EOF

cd "$repo_root"
env \
    -u GTK_THEME \
    -u GTK2_RC_FILES \
    -u ADW_DEBUG_HIGH_CONTRAST \
    -u ADW_DEBUG_ACCENT_COLOR \
    GSETTINGS_BACKEND=memory \
    XDG_CONFIG_HOME="$tmp_dir/config" \
    XDG_DATA_HOME="$tmp_dir/data" \
    XDG_CACHE_HOME="$tmp_dir/cache" \
    XDG_STATE_HOME="$tmp_dir/state" \
    ADW_DEBUG_COLOR_SCHEME="$adw_scheme" \
    NO_AT_BRIDGE=1 \
    cargo run -p notree-app -- "$workspace"
