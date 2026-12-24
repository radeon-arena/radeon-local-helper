# Radeon 部署助手（Radeon Deploy Helper）

[![build](https://github.com/radeon-arena/radeon-local-helper/actions/workflows/release.yml/badge.svg)](https://github.com/radeon-arena/radeon-local-helper/actions/workflows/release.yml)
[![release](https://img.shields.io/github/v/release/radeon-arena/radeon-local-helper)](https://github.com/radeon-arena/radeon-local-helper/releases)

[English](README.md) | 中文

在 AMD 显卡上部署本地大模型，用对话就行。说出想跑什么，它推荐框架和模型、写出分步方案，经你确认后在本机执行，最后给你一个本机 OpenAI 兼容地址，可以直接填进 Cherry Studio、VS Code 等客户端。

**状态**：Beta 版 0.3.2（2026-12-24）。支持 Windows 10/11 64 位和 Linux x86_64。**招募测试者**，尤其是用 Radeon 独立显卡的朋友，见[公开测试](docs/zh-CN/beta-testing.md)。

## 它做什么，不做什么

- 一个桌面应用加一个只监听 `127.0.0.1` 的本地服务（`rlh serve`）。方案、修复和推荐来自 [Radeon Arena](https://radeon-arena.com) 支持助手（A2A），本程序只执行你确认过的步骤。
- 只推荐，由你决定：框架、模型、运行方式、安装目录，写方案前都会先问你。
- 执行前每一步都显示命令和风险，确认一次后按顺序执行；某步失败就停下来问你。
- 每个部署的服务都记下装了什么，之后可以在对话里说“把这个模型删掉，框架留着”“换成 vLLM”。
- **不能离线用**：需要 Radeon Arena 账户（GitHub 或邮箱登录）和网络。
- **暂不支持** ComfyUI、Open WebUI 这类应用：目前只部署提供 OpenAI 兼容接口的大模型服务。
- **不是推理引擎**：它安装和运行现有的引擎（AMD Lemonade、llama.cpp、vLLM 等）。

## 支持的框架

Radeon Arena 会为下面这些框架推荐和写方案（同一份列表公开在 `https://radeon-arena.com/a2a/frameworks`）。说别的工具也可以，方案里会写明哪些未经测试。

| 框架 | Windows | Linux | 说明 |
|---|---|---|---|
| [AMD Lemonade](https://github.com/lemonade-sdk/lemonade) | ✓ | ✓ | AMD 官方的本地大模型服务：一个安装包，后端是 Vulkan 或 ROCm 的 llama.cpp |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | ✓ | ✓ | GGUF 模型，Vulkan 或 ROCm/HIP |
| [Ollama](https://github.com/ollama/ollama) | ✓ | ✓ | |
| [LM Studio](https://lmstudio.ai) | ✓ | ✓ | |
| [vLLM](https://github.com/vllm-project/vllm) | | ✓ | ROCm 容器，适合多请求并发 |
| [SGLang](https://github.com/sgl-project/sglang) | | ✓ | ROCm 容器 |
| [Strata](https://github.com/Niko1221/Strata) | ✓ | ✓ | 自带引擎，只跑少数几个大模型（Qwen3.8-Flash-Next、Qwen3.6-35B-A3B、Inkling-2-Mini 等）；RX 7000/9000、Radeon AI PRO R9700、Strix Halo |
| [Radiance](https://codeberg.org/StillDeadcode/radiance) | | ✓ | 只支持 AMD 显卡的推理引擎，自带内核，用一个 Docker 镜像运行 `.rad` 模型文件；RX 9000、Radeon AI PRO R9700、RX 7000、Strix Halo。能运行哪些模型因显卡系列而异 |

## 运行要求

- Windows 10 或 11，64 位；界面用系统自带的 Microsoft Edge 打开。
- 或 Linux x86_64，glibc 2.35 及以上（Ubuntu 22.04+）；界面用 Chrome、Chromium、Edge 或 Brave 打开，都没有时用默认浏览器。
- AMD Radeon 独立显卡，或 Ryzen AI / Strix Halo 集成显卡。

## 安装

从 [发布页](https://github.com/radeon-arena/radeon-local-helper/releases) 或 [radeon-arena.com/zh/local-helper](https://radeon-arena.com/zh/local-helper/) 下载，并用同名 `.sha256` 文件核对。

- **Windows**：运行 `RadeonLocalHelper-Setup-<版本>.exe`，先选语言、同意使用条款，再选安装位置。按当前用户装到 `%LOCALAPPDATA%\Programs\RadeonLocalHelper`，不需要管理员权限。安装包暂未签名，Windows 提示“已保护你的电脑”时点“更多信息”，再点“仍要运行”。
- **Linux**：解压 `RadeonLocalHelper-<版本>-linux-x86_64.tar.gz`，运行 `./install.sh`（不需要 root）。卸载运行 `~/.local/lib/RadeonLocalHelper/uninstall.sh`。

## 开始使用

1. 从开始菜单或应用菜单打开“Radeon Deploy Helper”。
2. 不登录也能打开：首页、本地服务、本机信息直接可用。第一次点 **一键部署** 或 **故障排查**，或在 **Assistant** 里发消息时，才需要登录 Radeon Arena。您可以用 GitHub 或邮箱验证码登录，也可以选择 **在其他设备上登录**，用手机扫码，核对两端确认码一致后再授权。这样本机的助手会登录 Radeon Arena，浏览器会话仍留在手机上。
3. 在 **首页** 点 **一键部署**：它在 **Assistant** 里开一段新对话，先让你选模型（推荐里的，或在“其它”里填任意模型名），再选适合它的推理框架，每步点 **确定**，没有合适的就点 **没有合适的，问问小助手** 说出需求。也可以直接到 **Assistant** 里打字：“当前机器适合部署什么模型？”“在本机部署一个代码生成模型”，或者提问、贴报错。设置界面、报错等截图可以直接粘贴或拖进输入框一起发。最后确认方案并在本机执行。已经装好的东西出了问题，在首页点 **故障排查**，把问题说给它。

需要管理员权限的步骤：Windows 上请以管理员身份运行本程序；Linux 上程序会暂停，由你在终端执行 `sudo` 命令（程序不代你输入密码）。

使用邮箱登录时，请等助手确认 Radeon Arena 已发送验证码。若服务返回异常，助手会提示错误，并保留之前的验证请求。

Assistant 默认使用 Radeon Arena 提供的在线模型。在 **设置** 里可以从 Radeon Arena 的列表里改选，也可以换成你自己的 OpenAI 兼容服务；模型要支持工具调用，API Key 只存在本机。

命令行：

```sh
rlh detect          # 查看程序检测到的硬件
rlh login           # 登录（打开浏览器）
rlh arena run "在本机部署一个代码生成模型"   # 出方案，逐步确认执行
rlh status          # 已部署的服务
```

## 数据与隐私

对话、执行记录、设置和下载的模型都存在你的电脑上（`%LOCALAPPDATA%\RadeonLocalHelper` 或 `~/.local/share/RadeonLocalHelper`）。每次请求发给 Radeon Arena 的是你的原话和状态文件：软硬件版本型号、内存和磁盘空间、已部署的服务、做到哪一步和结果，以及你在设置里写的备注。没有使用统计或遥测。详见[使用条款](docs/terms-of-use.txt)和[隐私政策](https://radeon-arena.com/zh/privacy/)。

## 文档

- [公开测试](docs/zh-CN/beta-testing.md)：测什么、怎么反馈
- [版本说明](docs/zh-CN/CHANGELOG.md)
- [开发说明](docs/zh-CN/development.md)：目录结构、构建、打包、约定
- [本地服务接口](docs/zh-CN/local-service-api.md)：给 Cherry Studio 等前端调用
- [使用条款](docs/terms-of-use.txt)（中英）

## 参与和反馈

- 问题和功能建议：提 [issue](https://github.com/radeon-arena/radeon-local-helper/issues)；提 PR 前请读 [贡献指南](CONTRIBUTING.zh-CN.md)。
- 安全问题：不要公开提 issue，见 [SECURITY.md](SECURITY.md)。
- 行为准则：[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)。

## 许可

MIT，见 [LICENSE](LICENSE)。本软件会修改你的系统（下载、执行命令、改配置，必要时以管理员身份运行），按现状提供，不作任何保证，风险由你自行承担。下载的模型和引擎受其各自许可约束。
