# AGENTS.md

给在本仓库里工作的编码代理（以及人）的简要说明。面向用户的介绍见 [README.md](README.md)，贡献流程见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 这是什么

Radeon 部署助手：Rust 写的桌面应用和本地服务，是 Radeon Arena 支持助手（A2A）的专用部署客户端。部署知识（推荐、方案、修复）来自 A2A；本仓库只做检测、执行用户确认过的步骤、记录部署、提供本地服务接口和界面。不要把部署知识写死进客户端。

## 目录

- `crates/rlh-core`：硬件检测（`hw.rs`）、A2A 客户端（`arena.rs`）、步骤执行（`agent.rs`）、下载源（`net.rs`）、部署记录（`deploy.rs`）、设置、本地 agent。
- `crates/rlh-server`：本地服务接口（axum），界面是单文件 `src/ui.html`。
- `crates/rlh-cli`：命令行 `rlh`；`crates/rlh-gui`：打开界面窗口的启动器。
- `installer/`：Windows 安装包（Inno Setup）；`packaging/linux/`：Linux 压缩包和安装脚本。
- `docs/`：版本说明、开发说明、本地服务接口、使用条款（中英）。

## 命令

```sh
cargo test --release --locked
cargo build --release --locked
```

改了 `ui.html` 的脚本：抽出 `<script>` 内容跑 `node --check`。

## 规则

- Windows 和 Linux 都要编译、测试通过。
- 进程用“程序 + 参数数组”启动，不经 shell；下载都核对 sha256。
- 本地服务只监听 `127.0.0.1`，所有接口校验 token；执行步骤必须带用户确认，只执行本会话里 A2A 下发过的步骤。
- 不替用户做决定：缺条件时列选项让用户选；连不上 huggingface.co 时问用户选下载源，不自动换。
- 界面文案：中文是 `EN` 字典的键，中英文一起改；用“您”和书面语；不向用户暴露内部构成。
- 行为变了同步文档：`docs/版本说明.md` 的“未发布”一节、`docs/开发说明.md`、`docs/本地服务接口.md`、`README.md` 和 `README.en.md`。
- 不提交密钥、token、个人路径、内网地址或内部机器名。
- 对外安装包只由 CI（打 `v<版本>` 标签）构建；版本号在 `Cargo.toml`、`Cargo.lock`、`installer/rlh.iss` 里一起改。
