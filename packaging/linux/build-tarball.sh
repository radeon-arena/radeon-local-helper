#!/usr/bin/env bash
# 打 Linux 安装包：packaging/linux/build-tarball.sh <版本> <cargo 的 release 目录> <输出目录>
# 输出 RadeonLocalHelper-<版本>-linux-x86_64.tar.gz，解压后运行 ./install.sh。
set -euo pipefail
version="$1"; rel="$2"; out="$3"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
name="RadeonLocalHelper-$version-linux-x86_64"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
d="$stage/$name"
mkdir -p "$d/docs" "$out"
install -m 755 "$rel/rlh" "$rel/rlh-gui" "$d/"
strip "$d/rlh" "$d/rlh-gui" 2>/dev/null || true
install -m 755 "$root/packaging/linux/install.sh" "$root/packaging/linux/uninstall.sh" "$d/"
install -m 644 "$root/LICENSE" "$root/README.md" "$root/assets/rlh.png" "$d/"
install -m 644 "$root/docs/terms-of-use.txt" "$root/docs/development.md" "$root/docs/local-service-api.md" "$d/docs/"
printf '%s\n' "$version" > "$d/VERSION"
# 文件顺序、属主和时间固定，同样的输入打出同样的包
mtime="$(git -C "$root" log -1 --format=%cI 2>/dev/null || date -u +%FT%TZ)"
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="$mtime" -C "$stage" -cf - "$name" | gzip -n -9 > "$out/$name.tar.gz"
echo "$out/$name.tar.gz"
