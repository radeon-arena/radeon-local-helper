# 公开测试

[English](../beta-testing.md) | 中文

Radeon 部署助手 0.3.1 在我们手上的几台机器上能用。现在想请手里有其他 AMD 硬件和环境的朋友试一试，告诉我们哪里会出问题。一次大约 30～60 分钟，另加模型下载时间。

## 想找的人

下面任何一种都有帮助，前两种最缺：

- Radeon 独立显卡：RX 9000 系列（RDNA4）、RX 7000 系列（RDNA3）、RX 6000 系列（RDNA2）、Radeon PRO。
- Windows 10/11 加 Radeon 独立显卡。
- Ryzen AI / Strix Halo 笔记本和小主机。
- Ubuntu 以外的 Linux 发行版（Fedora、Arch、openSUSE、Debian 等）。
- 访问 huggingface.co 很慢或连不上的网络。

## 需要准备

- Windows 10/11 64 位，或 Linux x86_64（glibc 2.35 及以上）。
- Radeon Arena 账户（GitHub 或邮箱登录，免费）。
- 放模型的磁盘空间（几 GB 到几十 GB，看选哪个模型）。
- 从[发布页](https://github.com/radeon-arena/radeon-local-helper/releases)下载的安装包。

会发送什么：每次请求 Radeon Arena 都带上您说的话和一份状态文件（软硬件版本、内存和磁盘空间、已部署的服务、当前步骤及结果）。没有遥测。详见 README 的[数据与隐私](../../README.zh-CN.md#数据与隐私)和[使用条款](../terms-of-use.txt)。

方案在您确认后会修改系统（安装软件包、下载模型、启动服务）。确认前请看清每一步，尽量用可以接受这些改动的机器。

## 测试内容

按顺序做，做几项都行。除了崩溃，看不懂、太慢、结果不对的地方也请记下来。

1. **安装**：下载，核对 `.sha256`，安装（Windows 先选语言；Linux 运行 `./install.sh`）并打开程序。不登录也能打开，先到首页；弹出登录框时再登录（GitHub 或邮箱验证码）。
2. **看本机信息**：打开“本机信息”页（首页也有一份摘要），显卡、驱动或 ROCm 版本、内存显示得对不对？
3. **先提问**：在 Assistant 里点示例“当前机器适合部署什么模型？”，回答是否符合您的硬件？
4. **部署**：在首页点 **一键部署**，先选模型、再选框架；或在 Assistant 里说出需求，比如“部署一个写代码用的模型”，或直接说模型、框架名。按选项选择，看方案，确认后执行。某一步失败时试试给出的修复。
5. **使用**：完成后从“本地服务”复制地址填进 Cherry Studio、VS Code 等客户端，或用 `curl` 调用，发一条消息。
6. **更换或移除**：在 Assistant 里说换模型、换框架，或移除已部署的东西（比如“把模型删掉，框架留着”），看剩下的是否符合您说的。
7. **故障排查**：在首页点 **故障排查**，描述问题、粘贴报错或附截图。
8. **可选**：从旧版本升级；在设置里换成自己的模型服务；切换界面语言。

## 怎么反馈

提一个[测试报告](https://github.com/radeon-arena/radeon-local-helper/issues/new?template=beta_report.yml)，每次测试一份即可，全部顺利也请提。“RX 7800 XT + Fedora 41 能用”就是有用的报告。

单个明确的问题请用[问题报告](https://github.com/radeon-arena/radeon-local-helper/issues/new?template=bug_report.yml)。日志和截图请去掉 API Key、token 和个人信息。安全问题按 [SECURITY.md](../../SECURITY.md) 私密报告，不要公开提。

中文、英文都可以。每份报告我们都会看，几天内回复。
