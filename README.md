# Radeon Deploy Helper

Windows 和 Linux 上的本地大模型部署助手：用 AMD 显卡在自己的电脑上搭建和运行大模型。方案和排障来自 [Radeon Arena](https://radeon-arena.com) 支持助手，本软件只在你确认后执行步骤。

- 下载：[radeon-arena.com/zh/local-helper](https://radeon-arena.com/zh/local-helper/)
- 系统：Windows 10／11 64 位，或 Linux x86_64（glibc 2.35 及以上，如 Ubuntu 22.04+）；AMD Radeon 独立显卡，或 Ryzen AI／Strix Halo 集成显卡
- Linux 安装：解压 `RadeonLocalHelper-<版本>-linux-x86_64.tar.gz`，运行 `./install.sh`（按当前用户安装，不需要 root）；卸载运行 `~/.local/lib/RadeonLocalHelper/uninstall.sh`
- 许可证：MIT，见 [LICENSE](LICENSE)
- 使用条款：[docs/使用条款.txt](docs/使用条款.txt)（[网页版](https://radeon-arena.com/zh/local-helper/terms/)）
- 开发：[docs/开发说明.md](docs/开发说明.md)、[docs/本地服务接口.md](docs/本地服务接口.md)、[docs/版本说明.md](docs/版本说明.md)

```powershell
cargo build --release
.\target\release\rlh.exe --help      # Linux：./target/release/rlh --help
```

本软件会修改你的系统（下载、执行命令、改配置，必要时以管理员身份运行）。按现状提供，不作任何保证；使用风险和责任由你自行承担，详见使用条款。

---

A local LLM setup assistant for Windows and Linux with AMD GPUs. Plans and fixes come from the [Radeon Arena](https://radeon-arena.com) support agent; the app runs steps only after you authorize them. Download: [radeon-arena.com/local-helper](https://radeon-arena.com/local-helper/). License: MIT ([LICENSE](LICENSE)). Terms: [docs/使用条款.txt](docs/使用条款.txt) ([web](https://radeon-arena.com/local-helper/terms/)). Provided as is, without warranty; you use it at your own risk.
