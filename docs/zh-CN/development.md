# Radeon 部署助手（Radeon Deploy Helper）开发说明

[English](../development.md) | 中文

版本变化见 [版本说明](CHANGELOG.md)，使用条款见 [使用条款](../terms-of-use.txt)。

仓库里的其他说明：[README](../../README.zh-CN.md)（[English](../../README.md)）、[参与贡献](../../CONTRIBUTING.zh-CN.md)、[安全政策](../../SECURITY.md)、[行为准则](../../CODE_OF_CONDUCT.md)、[给编码代理的说明](../../AGENTS.md)；issue 和 PR 模板在 `.github/`。行为变了要同步的文档见 CONTRIBUTING 的“提 PR 前”。

## 在其他设备上登录

桌面端请求 `POST /api/v1/login?qr=true`，不打开登录窗口。服务端用纯 Rust 的 `qrcodegen` 在本机将 Radeon Arena 设备授权地址编码成二维码。界面逐行绘制到画布，四周保留四个模块的白边，并显示确认码供核对。轮询和凭据保存沿用原有的设备授权流程。页面上显示的地址和二维码里的地址，都是本机所连 Radeon Arena 的设备授权页，所以连本机或预发服务（`RADEON_ARENA_AGENT_URL`）时同样可用。**用其他方式登录** 回到登录方式的选择；和关掉登录框一样，界面不再等待，已发给服务的那次授权留到过期。测试时应覆盖授权、拒绝、过期、返回，以及请求返回前关闭登录框。

## 结构

| 路径 | 内容 |
|---|---|
| `crates/rlh-core` | 核心：硬件检测（Windows 用 WMI/CIM，Linux 读 `/proc`、`/sys/class/drm` 和 `lspci`）、方案、下载与 sha256 校验、Lemonade 路径、llama.cpp 路径、进程管理、部署记录、推理验证 |
| `crates/rlh-server` | 本地服务接口（HTTP + SSE，见 [本地服务接口](local-service-api.md)）。前后端分离：桌面界面、Cherry Studio 等前端都只调这个接口 |
| `crates/rlh-core/src/arena.rs`、`agent.rs` | Radeon Arena A2A 客户端（登录、要方案、回答追问、上报报错、回报结果、问答）和步骤执行器。本程序是 A2A 的专用部署 agent：方案和排障都来自 A2A，本地只执行用户确认过的步骤 |
| `crates/rlh-server/src/ui.html` | 图形界面（单页，内嵌在本地服务里，`/ui`，只调用本地服务接口）。启动视图“正在连接 Radeon Arena…”→ 四页：首页（打开先到这里：一键部署、故障排查、本机配置）、Assistant、本地服务、本机信息。不登录也能打开；点一键部署、故障排查或在 Assistant 里发消息时弹出登录框（程序弹窗内 GitHub 授权、在其他设备上登录或邮箱验证码）。Assistant：一轮一条回应，署名 `RadeonAssistant (模型名)`，上面是助手的一两句话、下面是 A2A 结果（选项、方案、回答、修复），来源统一列在本轮最下面；选框架、选模型用输入框上方的选择面板；方案步骤一行一项（状态图标 + 标题，点开看命令和输出），执行时输入框上方显示待办；停止、重试、复制、创建分支、有帮助 / 无帮助、恢复到此消息之前；截图用图片按钮、粘贴或拖入添加（大图缩到长边 2000 像素；页面 CSP 只允许 `data:` 图片，所以文件读成 data URL，不用 `blob:`）；左侧边栏（新对话、搜索、最近的对话，可收起，窄于 700px 自动收起）。设置：主题（6 套，默认跟随系统）、语言（中文 / English）、助手模型（Radeon Arena 在线模型，列表从 Radeon Arena 读取；或用户自己的 OpenAI 兼容服务）。样式：商务风格覆盖层写在 `<style>` 末尾，只能用 `[data-theme=...]` 选择器（写 `:root` 会盖掉所有主题），窄窗口规则要在覆盖层之后重新声明。文案用“您”和书面语，中文是 `EN` 字典的键，改中文时连同字典一起改 |
| `crates/rlh-gui` | 图形界面启动器 `rlh-gui`（Windows 无控制台窗口）：没有本地服务就后台启动 `rlh serve`，再用应用窗口打开 `/ui`（本地服务 token 放在 URL 片段里传给页面）。Windows 用 Edge；Linux 依次找 Chrome、Chromium、Edge、Brave（Snap 版不用独立配置目录）；都没有用默认浏览器 |
| `packaging/linux` | Linux 压缩包：`build-tarball.sh` 打包，`install.sh`／`uninstall.sh` 按当前用户安装和卸载 |
| `crates/rlh-cli` | 命令行 `rlh`：直接调用核心，`rlh serve` 启动本地服务接口 |
| `plans/local-plan.json` | 内置方案（版本、下载地址、校验值、可选项与推荐）。以后由 A2A 按设备下发，代码不写死部署知识 |

命令行和桌面端都调用 `Client::register_start`。只有 HTTP 请求成功且回复含 `status: "code_sent"` 并且没有错误，才能更新待验证邮箱和安装 ID。代理返回的 HTML 页面或空回复也可能带有成功的 HTTP 状态码。

## 命令

```powershell
cargo build
.\target\debug\rlh.exe detect
.\target\debug\rlh.exe options
.\target\debug\rlh.exe deploy --framework lemonade --model qwen3.5-0.8b --backend vulkan
.\target\debug\rlh.exe deploy --framework llamacpp-vulkan --model qwen3.5-0.8b
.\target\debug\rlh.exe status
.\target\debug\rlh.exe stop
.\target\debug\rlh.exe serve          # 启动本地服务接口，写 daemon.json
.\target\debug\rlh.exe cloud models                      # 在线模型（Radeon Arena 端点，登录后可用）
.\target\debug\rlh.exe cloud chat "你好"                  # 测试在线模型

# Radeon Arena A2A（部署 agent）
.\target\debug\rlh.exe login                                   # 下面的 arena 命令需要先登录：打开浏览器登录 Radeon Arena（GitHub 或邮箱验证码）
.\target\debug\rlh.exe whoami / logout
.\target\debug\rlh.exe login --email you@example.com   # 备用：发验证码
.\target\debug\rlh.exe login --code 123456             # 校验，保存 token
.\target\debug\rlh.exe arena profile                         # 状态文件里的本机部分（每次请求现测）
.\target\debug\rlh.exe arena run "部署一个能写代码的模型"      # 一条龙：追问→方案→逐步确认执行→出错调用 A2A→回报
.\target\debug\rlh.exe arena start "…" / answer / issue / result / status / ask
```

Arena 凭据与 radeon-mcp 共用用户目录下的 `.config/radeon-arena/arena.json`（权限 0600）（只存本机，不进日志）；每段 A2A 对话的本机记录存在数据目录 `arena-sessions\<对话编号>.jsonl`：只往末尾追加，每行一份完整记录（任务号、当前情况 `current_state`、最近测得的本机情况、日志 `log`），以最后一行为准；读改写加锁，写到一半中断最多丢最后一行。日志每条记时间、动作、说明（做了什么）和结果（A2A 的回复或错误、步骤完成或失败、另开的新对话；请求还没回来时为空），覆盖每次请求、执行的步骤，以及回退、分叉、停止和过期续聊。A2A 只保留对话 24 小时，那是 A2A 自己的事；过期后（回“会话不存在”或“任务不存在”）本机不带任务号、附上这份描述重发，A2A 据此接着回答，不上传历史。完整对话只存在本机。环境变量 `RADEON_ARENA_AGENT_URL`、`RADEON_ARENA_TOKEN` 可覆盖地址和 token。

数据目录：Windows 为 `%LOCALAPPDATA%\RadeonLocalHelper`，Linux 为 `$XDG_DATA_HOME/RadeonLocalHelper`（默认 `~/.local/share/RadeonLocalHelper`，权限 0700），可用 `RLH_HOME` 覆盖；含 `lemonade\<版本>`、`llamacpp\<版本>\<变体>`、`models`、`logs`、`cache`、`state.json`。

## 约定

- 进程一律用“程序 + 参数数组”启动，不经 shell。
- 所有下载都核对 sha256，支持断点续传。
- 执行方案步骤前，命令里有 huggingface.co 地址而本机连不上时，不自动换源：本地服务返回 `need_source` 和三个站点能否连通，界面（命令行版在终端）请用户选 hf-mirror.com（同路径，并设 `HF_ENDPOINT`）、魔搭同名仓库的同一文件（先确认文件存在），或仍用 huggingface.co；同一会话只问一次。见 `crates/rlh-core/src/net.rs`。
- 嵌入的 lemond 只监听 127.0.0.1，关闭局域网广播，模型源默认 ModelScope，模型放在本程序目录，不写用户的 Hugging Face 缓存。
- 启动常驻服务前取消本进程标准句柄的继承标志，否则调用方（终端、界面）的输出管道会被服务占住而一直等待。
- A2A 下发的步骤：界面上用户确认整个方案（一次性授权）后按顺序执行，失败时停下询问，修复步骤逐条确认；命令行逐步确认；不改动、不增删；Windows 用 PowerShell 执行，`needs_admin` 的步骤在非管理员进程中拒绝执行并提示手动处理；失败输出脱敏（token、key、IP、用户目录）后交给 A2A，每步最多重试 3 次。
- 发给 A2A 的状态文件（请求里的 `state`）：本机部分（CPU、GPU 型号与驱动、内存总量和可用量、数据盘总量和剩余、系统版本、HIP SDK / Docker / Python 版本、已部署的服务及各自的 `footprint`）由 `hw.rs` 检测结果和本地服务列表生成，每次请求现测；当前情况（`situation`：框架、模型、做到哪一步、各步结果、报错和修复）由 `arena::advance` 按收发内容推出，按对话存在 `arena-sessions\<对话编号>.jsonl`（只追加，含动作日志）；备注取自设置里的“给 Radeon Arena 的备注”。GPU 架构按方案里的 `gpu_ids`（PCI ID → gfx）查得；只有 `1002:1586`（gfx1151）在本机实测过，其余为公开 PCI ID 资料，待各卡机器核对。

- 部署记录：方案执行完登记本地服务时，`Deployment.record` 记方案（每步命令）、A2A 给的 `footprint`（创建或改动的东西）、实际执行过的步骤和修复（命令、结果、下载源）、服务进程（PID、名称、可执行文件、命令行、端口），见 `arena_api::deployment_record`、`deploy::register_external`。有记录的服务停止后留在列表里。
- 本地 agent 的工具（`agent_api.rs` 的 `TOOLS`）：`start_deployment`（部署，也用于换模型、换框架）、`answer_step`（当前这一步）、`ask_arena`（提问、推荐）、`remove_deployment`（移除整个服务或其中一部分）。移除时把用户原话和 `deploy::removal_records()`（全部部署记录，不含 API Key）发给 A2A 的 `remove`；移除方案执行完调用 `.../removed`，按方案的 `removes` 更新列表（`deploy::finish_removal`：什么都不剩的去掉；服务进程删了但还留着框架等的记 `service_removed`，仍在列表里）。不加按钮或弹窗，移除和更换都在对话里做。
- 程序和内置方案里不写在线模型的名字：列表从 `GET {cloud.base_url}/models` 读取，第一个是默认模型（`cloud::models`、`cloud::pick`），服务端换模型不用发版。程序依赖服务端两点：列表是 OpenAI 格式且默认模型排第一；模型已下架时返回 `404`、`error.code` 为 `model_not_found`，程序据此重读列表，换成当前该用的模型重发一次（`local_agent::complete`）。

## 安装包

本机打包只用于本机测试，不对外发布：

```powershell
cargo build --release
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\rlh.iss   # 输出 target\installer\RadeonLocalHelper-Setup-<版本>.exe
```

对外发布的安装包只用 GitHub Actions（`.github/workflows/release.yml`）构建：

1. 改 `Cargo.toml`、`Cargo.lock` 和 `installer/rlh.iss` 里的版本号，在 `CHANGELOG.md` 写好 `## <版本> (<日期>)` 一节（中文写在 `docs/zh-CN/CHANGELOG.md`），提交推到 main（推 main 和 PR 也会构建测试，安装包只作运行附件）。
2. 打标签 `v<版本>` 并推送：流水线检查标签与 `Cargo.toml` 版本一致，测试、编译、打包，建 GitHub Release，附安装包和 `.sha256`，发布说明取 `CHANGELOG.md` 里对应的一节。
3. 网站下载页从这个 Release 取安装包，核对 SHA-256 后放到 `/downloads/`，再更新下载页上的版本、大小和 SHA-256。

Rust 版本固定在 `rust-toolchain.toml`，依赖按 `Cargo.lock`（`--locked`）。流水线同时打 Windows 安装包（windows-2022）和 Linux 压缩包（ubuntu-22.04，glibc 2.35，新发行版都能运行）。

本机试用线上构建（不本机打包）：Actions 运行的产物 `installer-windows`／`installer-linux`，公开仓库可不登录经 `https://nightly.link/radeon-arena/radeon-local-helper/actions/artifacts/<产物id>.zip` 下载（产物 id 见 `https://api.github.com/repos/radeon-arena/radeon-local-helper/actions/runs/<运行id>/artifacts`），解压后核对 `.sha256` 再装。

### Windows

- 安装包先选语言（简体中文 / English）；安装前按所选语言显示使用条款（编译时由 `installer/split-terms.ps1` 把 `docs/terms-of-use.txt` 按分隔线拆成中英两份），同意才能继续；条款也装到程序目录 `docs\`，设置里的“关于”有使用条款、隐私政策和源代码链接。
- 按当前用户安装，不需要管理员：`%LOCALAPPDATA%\Programs\RadeonLocalHelper`；自动加入用户 PATH；开始菜单主入口“Radeon Deploy Helper”打开图形界面（同时建桌面快捷方式），另有“登录 Radeon Arena（GitHub）”“命令行”“启动本地服务接口”“卸载”。升级时先 `rlh shutdown` 只停旧版本地服务接口，已部署的模型服务不受影响。
- 卸载：先运行 `rlh stop`（停 lemond、llama-server 和本地服务接口），再删程序、开始菜单、PATH 和卸载项；询问是否删除 `%LOCALAPPDATA%\RadeonLocalHelper`（模型、引擎、日志、状态），默认保留；静默卸载加 `/DELETEDATA` 才删。再询问是否删除账户信息和个人设置（目录清单在 `rlh.iss` 的 `UserDataDirs`，目前是与 radeon-mcp 共用的 `%USERPROFILE%\.config\radeon-arena`），默认保留；`/DELETEDATA` 同样会删。
- 安装界面语言：简体中文用 `installer/ChineseSimplified.isl`（来自 kira-96/Inno-Setup-Chinese-Simplified-Translation），英文用 Inno 自带的 `compiler:Default.isl`；开始菜单项和卸载提示在 `[CustomMessages]` 里按语言写。第一次安装（数据目录里还没有 `settings.json`）时，程序界面语言设为安装时选的语言。

### Linux

- 安装包 `RadeonLocalHelper-<版本>-linux-x86_64.tar.gz`，解压后 `./install.sh`：显示使用条款，输入 y 同意（`--yes` 跳过询问）；不能用 root 运行。
- 程序装到 `~/.local/lib/RadeonLocalHelper`，`rlh`、`rlh-gui` 链到 `~/.local/bin`，应用菜单入口 `~/.local/share/applications/radeon-deploy-helper.desktop`，图标装到 `~/.local/share/icons/hicolor/256x256/apps`。升级时先 `rlh shutdown`，已部署的模型服务不受影响。
- 卸载 `~/.local/lib/RadeonLocalHelper/uninstall.sh`：先 `rlh stop`，再删程序、链接和菜单入口；询问是否删除数据目录和 `~/.config/radeon-arena`（默认保留），`--delete-data`／`--keep-data` 不询问。
- 执行器用 `bash -lc`，以当前用户运行，没有终端。需要 root 的步骤（方案标了 `needs_admin`，或命令里有 `sudo`／`pkexec`）：以 root 运行或 `sudo -n true` 成功时照常执行；否则界面把它当手动步骤，请用户把命令复制到终端执行后继续。A2A 端也按 `executor: bash` 把需要 root 的命令单独成步。
- 状态文件的软件部分带 `kernel`、`rocm`（`/opt/rocm/.info/version`）和 `kfd_access`（当前用户能否读写 `/dev/kfd`）。
- 命令行 `rlh deploy` 用的内置引擎包只有 Windows 版；Linux 上请在 Assistant 里部署。
- 本机测试打包：`cargo build --release && bash packaging/linux/build-tarball.sh <版本> target/release dist`（只在本机用）。

## 网络代理

访问 Radeon Arena、在线模型和下载时，HTTP 客户端走系统代理（reqwest `system-proxy` 特性：Windows 读注册表 `Internet Settings` 的 ProxyServer/ProxyOverride，与 Edge 一致；Linux 读 `https_proxy`、`no_proxy` 等环境变量）；访问本机服务（Lemonade、llama-server、本地服务接口健康检查）的客户端一律 `no_proxy()`。
