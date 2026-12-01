# 安全政策 / Security Policy

## 支持的版本 / Supported versions

| 版本 Version | 安全修复 Security fixes |
|---|---|
| 0.3.x | 是 Yes |
| 0.2.x 及更早 / older | 否，请升级 No – please upgrade |

## 报告漏洞 / Reporting a vulnerability

请不要在公开的 issue、PR 或讨论里报告安全问题。请在本仓库的 [Security 页面点“Report a vulnerability”](https://github.com/radeon-arena/radeon-local-helper/security/advisories/new) 私密提交。无法使用时再发邮件到 admin@radeon-arena.com，标题注明“security”。请写明：受影响的版本、可复现的最小步骤、你观察到的影响，以及修复建议（如有）。用了 AI 工具的请说明，并确认已自己核对过结果。

Please do not report security problems in public issues, pull requests or discussions. Report privately with ["Report a vulnerability"](https://github.com/radeon-arena/radeon-local-helper/security/advisories/new) on this repository's Security tab. Only if you cannot use it, email admin@radeon-arena.com with "security" in the subject. Include the affected version, minimal reproduction steps against a released version, the impact you observed, and any suggested fix. If you used AI tools, say so and confirm you verified the result yourself.

## 我们的回应 / What to expect

- 5 个工作日内确认收到。/ Acknowledgement within 5 business days.
- 14 天内给出判断（接受、不属于漏洞、或需要更多信息）。/ A triage decision within 14 days.
- 修复和公告日期与你商定，一般在报告后 90 天内。/ Fix and advisory date agreed with you, normally within 90 days.
- 公告中会致谢报告人，除非你不希望署名。本项目没有漏洞奖励。/ We credit reporters unless you prefer otherwise. There is no bug bounty.

## 范围 / Scope

范围内 / In scope:

- 本仓库的程序：桌面界面、本地服务接口（`rlh serve`，只应监听 `127.0.0.1` 并校验 token）、命令行、安装包和 Linux 安装脚本。
  The code in this repository: the desktop UI, the local service (`rlh serve`, which must listen only on `127.0.0.1` and check its token), the CLI, the installer and the Linux install scripts.
- 例如：本地服务能被其他网站或本机其他用户调用、执行了用户没有确认的命令、凭据或 API Key 被写进日志或发给第三方、安装或升级时被替换成别的文件。
  For example: the local service reachable from web pages or other local users, commands run without the user's approval, credentials or API keys written to logs or sent to third parties, files replaced during install or upgrade.

范围外 / Out of scope:

- 用户确认后执行的方案命令本身会修改系统，这是设计行为；方案内容有误请提普通 issue。
  Plan commands change the system after the user approves them; that is by design. Report wrong plans as normal issues.
- 第三方推理引擎、模型和驱动的漏洞，请报告给相应项目。
  Vulnerabilities in third-party engines, models and drivers: report them upstream.
- Radeon Arena 网站和在线服务的问题同样发到上面的邮箱，但不按本仓库的版本表处理。
  Problems in the Radeon Arena website and online services: use the same address; they are handled outside this version table.
- 没有可复现步骤的自动扫描结果。/ Automated scanner output without a reproducible case.
