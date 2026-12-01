#!/usr/bin/env bash
# Radeon 部署助手（Radeon Deploy Helper）Linux 安装脚本。按当前用户安装，不需要 root。
#
#   ./install.sh            显示使用条款，同意后安装
#   ./install.sh --yes      已阅读并同意使用条款（不再询问，用于脚本安装）
#
# 程序装到 ~/.local/lib/RadeonLocalHelper，命令 rlh、rlh-gui 链到 ~/.local/bin，
# 应用菜单入口 ~/.local/share/applications/radeon-deploy-helper.desktop。
# 数据（模型、引擎、日志、对话）在 ~/.local/share/RadeonLocalHelper，登录凭据在 ~/.config/radeon-arena（与 radeon-mcp 共用）。
# 卸载：~/.local/lib/RadeonLocalHelper/uninstall.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
yes=0
for a in "$@"; do
  case "$a" in
    --yes|-y) yes=1 ;;
    -h|--help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "未知参数：$a" >&2; exit 2 ;;
  esac
done

if [[ "$(id -u)" == "0" ]]; then
  echo "请用普通用户运行（不要用 sudo）：程序按用户安装，需要 root 的部署步骤会单独提示。" >&2
  exit 1
fi
if [[ "$(uname -m)" != "x86_64" ]]; then
  echo "目前只提供 x86_64 版本，本机是 $(uname -m)。" >&2
  exit 1
fi

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$HOME/.local/lib/RadeonLocalHelper"
bin="$HOME/.local/bin"
version="$(cat "$here/VERSION" 2>/dev/null || echo "?")"

if [[ $yes -ne 1 ]]; then
  echo "Radeon 部署助手 $version 使用条款："
  echo
  if [[ -t 0 && -t 1 ]]; then "${PAGER:-less}" "$here/docs/terms-of-use.txt" 2>/dev/null || cat "$here/docs/terms-of-use.txt"; else cat "$here/docs/terms-of-use.txt"; fi
  echo
  read -r -p "同意以上使用条款并安装？输入 y 继续：" ans
  [[ "$ans" == "y" || "$ans" == "Y" ]] || { echo "已取消。"; exit 1; }
fi

# 升级：只停旧版本地服务接口，已部署的模型服务不受影响
if [[ -x "$app/rlh" ]]; then
  "$app/rlh" shutdown >/dev/null 2>&1 || true
fi

mkdir -p "$(dirname "$app")" "$bin" "$data_home/applications" "$data_home/icons/hicolor/256x256/apps"
tmp="$(mktemp -d "$app.new.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
install -m 755 "$here/rlh" "$here/rlh-gui" "$here/uninstall.sh" "$tmp/"
install -m 644 "$here/VERSION" "$here/LICENSE" "$here/rlh.png" "$tmp/"
mkdir -p "$tmp/docs"
install -m 644 "$here"/docs/* "$tmp/docs/"
rm -rf "$app.old"
if [[ -e "$app" ]]; then mv "$app" "$app.old"; fi
mv "$tmp" "$app"
chmod 755 "$app"
rm -rf "$app.old"
trap - EXIT

ln -sfn "$app/rlh" "$bin/rlh"
ln -sfn "$app/rlh-gui" "$bin/rlh-gui"
install -m 644 "$app/rlh.png" "$data_home/icons/hicolor/256x256/apps/radeon-deploy-helper.png"
cat > "$data_home/applications/radeon-deploy-helper.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Radeon Deploy Helper
Name[zh_CN]=Radeon 部署助手
Comment=Deploy local LLMs on AMD GPUs with Radeon Arena
Comment[zh_CN]=用 AMD 显卡在本机部署大模型
Exec=$app/rlh-gui
Icon=radeon-deploy-helper
Terminal=false
Categories=Development;Utility;
StartupNotify=false
EOF
command -v update-desktop-database >/dev/null && update-desktop-database "$data_home/applications" >/dev/null 2>&1 || true

echo "已安装 Radeon 部署助手 $version 到 $app"
echo "打开：应用菜单里的“Radeon Deploy Helper”，或运行 rlh-gui；命令行：rlh --help"
case ":$PATH:" in
  *":$bin:"*) ;;
  *) echo "提示：$bin 不在 PATH 里，命令行请用 $app/rlh，或把 $bin 加进 PATH。" ;;
esac
if [[ -e /dev/kfd && ! ( -r /dev/kfd && -w /dev/kfd ) ]]; then
  echo "提示：当前用户不能访问 /dev/kfd（ROCm 需要）。部署时助手会给出处理步骤，一般是把用户加入 render、video 组后重新登录。"
fi
