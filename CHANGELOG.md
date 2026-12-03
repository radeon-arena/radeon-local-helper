# Changelog

All notable changes to Radeon Deploy Helper. [中文版本说明](docs/zh-CN/CHANGELOG.md)

## Unreleased

- Plans now run in the background with the local agent supervising them, instead of the page running step by step. Steps have no time limit any more (the 1-hour limit is gone): every 2 minutes the agent checks whether the step is still making progress (output, size of the files it writes, download speed), keeps waiting while it is, and stops a step that is stuck or far too slow, together with its child processes. Each time a step finishes, the agent checks the result and decides to continue or report it, so a command that exits 0 without doing its job is caught. Failures and stops go to Radeon Arena with the reason, run time and the start and end of the output (the reason used to be cut off). Safe fixes (no admin rights, not high risk) are run by the agent, which then retries the step or continues; download sources, manual steps, risky fixes and repeated failures still wait for you. The agent's notes appear in the conversation.
- Commands in a plan now use the Windows system proxy (curl, git and pip ignored it before, so GitHub downloads crawled at 50–100 KB/s behind a proxy).
- Steps no longer fail with "Get-FileHash is not recognized" when the helper was started from PowerShell 7.
- Removing a service no longer fails with "HTTP 413 Payload Too Large" once several services are recorded: the deployment records sent to Radeon Arena keep only the start of each command and the last result of each step.
- Loopback addresses such as `127.0.0.1:8081` are no longer masked as `<ip>` in messages sent to Radeon Arena.
- Public beta: a [beta testing guide](docs/beta-testing.md) and a "Beta test report" issue form.
- Documentation is now English by default, with Chinese versions alongside (`README.zh-CN.md`, `CONTRIBUTING.zh-CN.md`, `docs/zh-CN/`). The terms of use file is now `docs/terms-of-use.txt`; the Windows installer removes the old Chinese-named documents from the program folder on upgrade.

## 0.3.0 (2026-12-01)

- Radeon Arena recommends and you decide: when you have not chosen a framework it recommends the best fit and asks you to confirm; when the ways to run it differ noticeably, or an install folder is needed, it asks first; when the PC lacks something, it lists the options instead of switching paths on its own.
- New example on the start page, "Which models suit this PC?"; the busy message is shorter.
- The default assistant model is now DeepSeek-V4-Flash (a Radeon Arena online model; you can switch to your own model service in Settings).
- The Windows installer asks for a language first (Simplified Chinese / English); the installer pages, terms of use, Start menu entries and uninstall prompts follow it, and on a first install the app uses that language too (existing settings are kept).
- Deployments are fully recorded in Local services: the plan and each command, what the plan created or changed (folders, files, packages, containers, images, user groups, kernel parameters and so on), the steps and fixes that actually ran, and the server process.
- Removing and switching work like deploying, in the Assistant: for example "delete the Qwen model but keep the framework" or "switch to vLLM". The helper sends your words and the deployment records to Radeon Arena, which asks when something is unclear and then gives a removal or deployment plan; each command runs after you confirm. When switching, it offers to reuse what is installed and asks what to do with the old service. If only the model is removed, the framework stays in Local services for reuse or later removal. Recorded services stay in the list after you click Stop.
- When this PC cannot reach huggingface.co, the download source is no longer switched automatically: at the download step you are asked whether to use hf-mirror.com, ModelScope (modelscope.cn) or keep huggingface.co, with each site's reachability shown; asked once per conversation.
- Linux (x86_64) support: the release also ships `RadeonLocalHelper-<version>-linux-x86_64.tar.gz`; unpack it and run `./install.sh` to install for the current user, with a "Radeon Deploy Helper" entry in the application menu. Hardware detection reads `/proc`, `/sys` and `lspci`; the state file carries the kernel, ROCm version and `/dev/kfd` access; commands run in bash; steps that need sudo are run by you in a terminal (the app never types your password), and the UI pauses until you are done.
- Renamed to Radeon Deploy Helper (Radeon 部署助手); program file names, install folder and data folder are unchanged, and upgrading removes the Start menu folder and desktop shortcut with the old name.
- Each step of a plan shows the risk Radeon Arena assigned (high, caution) and why, summarised above the step list; steps that need administrator rights cannot start unless the app runs as administrator, so a plan does not fail halfway; one confirmation authorizes all commands.
- Radeon Arena keeps conversations for 24 hours only; after that, the app continues from the local state file without uploading history. Every request carries the state file: hardware and software versions, memory and disk space, running services, the current situation (framework, model, how far the steps got, their results) and the notes from Settings.
- The terms of use are shown before installing and must be accepted; Settings has a new About section (version, terms of use, privacy policy, source code).
- Sign-in credentials moved to `%USERPROFILE%\.config\radeon-arena` (shared with radeon-mcp); the migration code for the old AMDLocalLLMHelper name was removed.
- Source code published on GitHub.

## 0.2.0 (2026-11-28)

**Conversation**
- One response per turn, signed `RadeonAssistant (model name)`, where the model name follows the model actually used. A sentence or two from the assistant on top, the Radeon Arena result below (recommendation, options, plan, answer, fixes).
- Asking for a recommendation gives one directly: model, quantization, size, measured speed on this PC and the framework that suits it (AMD Lemonade first on Windows). At least three when no number is given.
- Asking to deploy without naming a framework or model opens the choice panel: at least three frameworks, Lemonade first, then at least three models. Asking only for model recommendations gives models directly, with Lemonade as the default framework.
- Questions after a plan get answers without a new plan; the plan is redone only when you ask to change it.
- Speed questions always get numbers: measured results when available, otherwise an estimate from memory bandwidth with the basis stated.
- Short, itemised, formal replies that only state what was found; citations and sources are listed at the bottom of each turn.

**Plans and execution**
- Plans are split by goal, usually 3–5 steps (get the framework, download the model, start and wait until ready, test request); model downloads are no longer one step per file.
- Plan steps are one line each (status icon and title); expand a step for its command, expected result and output.
- During execution, a to-do list above the input box checks off each step; manual steps, retries, skips and fixes share the same list.
- The "Done, continue" button for manual steps is no longer hidden behind the input box.

**Interface**
- Business style: neutral grey and white, thin-bordered panels; red only for the brand mark, the current page and "Confirm the plan and run it on this PC".
- Formal wording throughout the UI.
- After retry, restore or opening a past conversation, the view stays on the latest message.
- Below 700 px the sidebar collapses to a column of icons.
- Six themes in Settings (follows the system by default).

**Other**
- Prompts and routing of the assistant model (Radeon Arena online model by default, or your own OpenAI-compatible model) were adjusted: recommendation requests ask the A2A instead of being treated as deployments.

## 0.1.0 (2026-11-27)

First preview: GitHub sign-in to Radeon Arena; deploying through the Assistant conversation (recommend a framework and model, run steps on this PC after confirmation, hand failures back to Radeon Arena for fixes); local service management; system information; Chinese / English; your own assistant model (BYOK); stop, retry, copy, branch, feedback, restore checkpoints and local conversation history.
