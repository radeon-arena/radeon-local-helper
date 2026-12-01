#!/usr/bin/env bash
# Radeon 部署助手（Radeon Deploy Helper）Linux 卸载脚本。
#
#   ~/.local/lib/RadeonLocalHelper/uninstall.sh                删除程序；询问是否删除数据和登录凭据（默认保留）
#   ~/.local/lib/RadeonLocalHelper/uninstall.sh --delete-data  同时删除数据和登录凭据，不询问
#   ~/.local/lib/RadeonLocalHelper/uninstall.sh --keep-data    保留数据和登录凭据，不询问
#
# 先停掉本程序启动的服务（lemond、llama-server、本地服务接口），再删程序、命令链接和应用菜单入口。
set -euo pipefail

mode=ask
for a in "$@"; do
  case "$a" in
    --delete-data) mode=delete ;;
    --keep-data) mode=keep ;;
    -h|--help) sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "未知参数：$a" >&2; exit 2 ;;
  esac
done

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$HOME/.local/lib/RadeonLocalHelper"
bin="$HOME/.local/bin"
data="$data_home/RadeonLocalHelper"
creds="$HOME/.config/radeon-arena"

if [[ -x "$app/rlh" ]]; then
  "$app/rlh" stop >/dev/null 2>&1 || true
  "$app/rlh" shutdown >/dev/null 2>&1 || true
fi

for l in "$bin/rlh" "$bin/rlh-gui"; do
  # 只删指向本程序的链接
  if [[ -L "$l" && "$(readlink "$l")" == "$app/"* ]]; then rm -f "$l"; fi
done
rm -f "$data_home/applications/radeon-deploy-helper.desktop" "$data_home/icons/hicolor/256x256/apps/radeon-deploy-helper.png"
command -v update-desktop-database >/dev/null && update-desktop-database "$data_home/applications" >/dev/null 2>&1 || true
rm -rf "$app"
echo "已删除程序。"

ask() {
  local q="$1"
  [[ $mode == delete ]] && return 0
  [[ $mode == keep || ! -t 0 ]] && return 1
  read -r -p "$q [y/N] " ans
  [[ "$ans" == "y" || "$ans" == "Y" ]]
}
if [[ -d "$data" ]] && ask "删除已下载的模型和数据（$data）？"; then
  rm -rf "$data"; echo "已删除 $data"
fi
if [[ -d "$creds" ]] && ask "删除 Radeon Arena 登录凭据（$creds，与 radeon-mcp 共用，删除后两边都要重新登录）？"; then
  rm -rf "$creds"; echo "已删除 $creds"
fi
