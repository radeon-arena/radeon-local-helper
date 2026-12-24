# Changelog

All notable changes to Radeon Deploy Helper. [中文版本说明](docs/zh-CN/CHANGELOG.md)

## 0.3.2 (2026-12-24)

- The app now reads the list of online models from Radeon Arena instead of having a model name built in. It uses Radeon Arena's default model (the first on the list), and **Settings** shows the list so you can pick another one. When the list changes on the website, the app follows without an update: a model that is no longer offered is replaced by the current default.
- **Test connection** in Settings names the model that answered.
- Choose **Sign in on another device** to approve Radeon Deploy Helper from your phone. The app generates the QR code locally and leaves your browser closed.
- Email sign-in now waits for Radeon Arena to confirm that it sent a code before asking you to enter it. An empty or unexpected reply shows an error.

## 0.3.1 (2026-12-10)

- New **Home** page, shown when the app opens, with two buttons. **One-click deploy** opens a new conversation in Assistant and asks for the model first (suggested models, or type a model family, a model name or a link under **Other**), then a framework for it, with **OK** and **None fits? Ask the assistant** at each step. **Troubleshoot** opens a new conversation for you to describe a problem, paste an error or attach a screenshot. The page also lists what about this PC affects a deployment (OS, GPU, VRAM, memory, CPU, free disk, GPU driver, HIP SDK or ROCm, Docker, Python). The Assistant page itself is unchanged: you can still type any request or question there.
- The app opens without signing in. Home, Local services and This PC work right away; a sign-in box appears only when you click **One-click deploy** or **Troubleshoot**, or send a message in the Assistant, and what you were doing continues after you sign in. Signing out keeps the app open.
- Sign in with an email code in the app, alongside GitHub: enter your email, then the code it receives. Before this the email code worked only from the command line (`rlh login --email`).
- Screenshots in the Assistant: attach images to a message with the image button, by pasting (Ctrl+V) or by dropping them on the input box (PNG, JPEG, WebP or GIF; up to 4 per message, 5 MB each; large images are scaled down). They go to Radeon Arena with your words, which reads the settings, versions, speeds and error messages in them and answers with that in mind. The conversation keeps small thumbnails; the original images are not saved on this PC.
- You can start a new conversation while the Assistant is still working on the last message: that conversation keeps running in the background and appears in the list when it is done. Before this, **New chat** did nothing until the reply arrived. While a plan is running on this PC, finish or stop it first.
- Local services: each service is now a card, with its full name, status and **Stop** on the first line and the address, model name and API key in three equal columns below; long names no longer squeeze into a narrow column.
- The window title bar no longer repeats the mark and product name shown at the top left of the app. The taskbar and Alt+Tab still show both.
- Signing in from the app or with `rlh login` now uses Radeon Arena's standard OAuth 2.0 device authorization (RFC 8628) instead of the earlier endpoints. Nothing changes in how you sign in; on your account page the device is listed as "OAuth: Radeon-Deploy-Helper".
- Fixed: the app was shown in Chinese the first time it opened, even when English was chosen in the installer; the language took effect only after signing in. The app, including the sign-in box, now follows the chosen language from the first start. The sign-in box's hint now says what the sign-in window shows (GitHub or an email code, then Authorize).
- Fixed: when you pressed Deny in the sign-in window, the app kept showing "Waiting for authorization" until the request expired (up to 10 minutes). It now closes the window and says the request was denied within a few seconds, and you can sign in again right away. `rlh login` reports the refusal the same way.
- Fixed: after Radeon Arena turned a request down (an off-topic question, a request it could not accept), every later message in the same conversation failed with "Task ... is in terminal state". The next message now starts a new Radeon Arena session.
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
