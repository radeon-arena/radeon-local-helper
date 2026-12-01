# 参与 Radeon 部署助手

[English](CONTRIBUTING.md) | 中文

欢迎提 issue 和 PR：修 bug、补测试、改文档和界面文案、补显卡识别（`plans/local-plan.json` 里的 `gpu_ids`）、在你的 AMD 机器上试用并反馈，都很有用。

先说清楚哪些我们一般不收，免得双方白忙：

- 把部署知识写死在客户端里。方案和排障来自 Radeon Arena 支持助手，客户端只负责执行用户确认过的步骤；想改推荐或方案内容，请提 issue 说明场景。
- 新增运行时依赖、换界面框架、大范围格式化或重构。动手前先开 issue 商量。
- 只为某一台机器写的特殊处理，又没有说明为什么通用不了。

issue 和 PR 用中文或英文都可以。

## 准备环境

需要 Rust（版本固定在 `rust-toolchain.toml`，rustup 会自动安装）。

```sh
git clone https://github.com/radeon-arena/radeon-local-helper.git
cd radeon-local-helper
cargo test --release --locked      # 全部测试，应全部通过
cargo build --release --locked
./target/release/rlh detect        # Windows：.\target\release\rlh.exe detect
```

- Windows 和 Linux 都要能编译、测试通过；CI（`.github/workflows/release.yml`）在 windows-2022 和 ubuntu-22.04 上各跑一遍。
- 改了 `crates/rlh-server/src/ui.html` 的脚本，提交前用 Node 检查语法：把 `<script>` 里的内容抽出来跑 `node --check`。
- 改界面文案时，中文是 `EN` 字典的键，中英文要一起改。
- 本地调试界面：`rlh serve` 后用 `rlh-gui` 打开，或看[开发说明](docs/zh-CN/development.md)。

## 提 PR 前

- 一个 PR 只做一件事；无关的本地改动和重构分开提。
- 行为变了就同步文档：`CHANGELOG.md` 的 “Unreleased” 一节和中文的 [版本说明](docs/zh-CN/CHANGELOG.md)、开发说明、本地服务接口和 README（每份改动的文档中英文都要改）。
- 提交说明用英文，一句话写清改了什么、为什么，用祈使句，例如：`Ask the user to pick a download source when huggingface.co is unreachable`。
- 不要提交密钥、token、个人路径或内网地址；日志和截图先打码。
- 用了 AI 工具的，在 PR 里说明，并确认你自己检查过每一处改动。

## 提交之后

- 维护者通常一周内回复。需要改的会在评审里说明；两周没有动静可以在 PR 里提醒。
- 合并后随下一个版本发布。安装包只由 CI 在打 `v<版本>` 标签时构建，本机打的包不对外发布。

## 遇到问题

- 使用问题和 bug：提 [issue](https://github.com/radeon-arena/radeon-local-helper/issues)，附上系统、显卡、程序版本，以及出错时界面或 `rlh` 的输出。
- 安全问题不要公开提，见 [SECURITY.md](SECURITY.md)。
- 参与即表示同意遵守[行为准则](CODE_OF_CONDUCT.md)。
