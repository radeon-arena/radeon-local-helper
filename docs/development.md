# Radeon Deploy Helper developer guide

[中文](zh-CN/development.md) | English

Release history is in the [changelog](../CHANGELOG.md); the terms of use are in [terms-of-use.txt](terms-of-use.txt). Other repository documents: [README](../README.md), [CONTRIBUTING](../CONTRIBUTING.md), [SECURITY](../SECURITY.md), [CODE_OF_CONDUCT](../CODE_OF_CONDUCT.md), [AGENTS.md](../AGENTS.md); issue and pull request templates are under `.github/`. Which documents to update when behaviour changes is listed in CONTRIBUTING under "Before you open a pull request".

## Approving sign-in on another device

The desktop asks for `POST /api/v1/login?qr=true` without opening a browser. The server uses the pure Rust `qrcodegen` crate to encode the Radeon Arena device page locally. The UI draws the returned rows on a canvas with a four-module white border and shows the user code for comparison. The existing device flow handles polling and credentials. The address shown and the one in the QR are the device page of the Radeon Arena service the helper is connected to, so the flow also works against a local or staging service (`RADEON_ARENA_AGENT_URL`). **Other ways to sign in** goes back to the choices; like closing the dialog, it stops waiting in the UI and leaves the request already sent to the service to expire. Test approval, refusal, expiry, going back, and closing the dialog before the request returns.

## Layout

| Path | Contents |
|---|---|
| `crates/rlh-core` | Core: hardware detection (WMI/CIM on Windows; `/proc`, `/sys/class/drm` and `lspci` on Linux), plans, downloads with sha256 checks, the Lemonade path, the llama.cpp path, process management, deployment records, inference checks |
| `crates/rlh-server` | The local service (HTTP + SSE, see [local service API](local-service-api.md)). Front end and back end are separate: the desktop UI, Cherry Studio and other front ends only call this API |
| `crates/rlh-core/src/arena.rs`, `agent.rs` | Radeon Arena A2A client (sign-in, plans, follow-up answers, error reports, results, questions) and the step executor. This program is the A2A's dedicated deployment agent: plans and fixes come from the A2A, and the local side only runs steps the user has approved |
| `crates/rlh-server/src/ui.html` | The UI: a single page embedded in the local service at `/ui` that only calls the local service. Start view "Connecting to Radeon Arena…" → four pages: Home (opens first: One-click deploy, Troubleshoot, this PC's configuration), Assistant, Local services, This PC. No sign-in is needed to open the app; a sign-in box (GitHub in an app window, approval on another device, or an email code) appears on One-click deploy, Troubleshoot or the first message in Assistant. Assistant: one response per turn signed `RadeonAssistant (model name)`, a sentence or two from the assistant above the A2A result (options, plan, answer, fixes), sources at the bottom of the turn; framework and model choices in a panel above the input box; plan steps one line each (status icon and title, expand for command and output); a to-do list above the input box while running; stop, retry, copy, branch, helpful / not helpful, restore to before this message; screenshots attached with the image button, paste or drop (scaled to a 2000 px long edge when large; the page CSP allows only `data:` images, so files are read as data URLs, not `blob:`); a left sidebar (new chat, search, recent chats; collapsible, collapses below 700 px). Settings: theme (six, follows the system by default), language (Chinese / English), assistant model (a Radeon Arena online model, with the list read from Radeon Arena, or the user's own OpenAI-compatible service). Styles: the business-style overlay is at the end of `<style>` and may only use `[data-theme=...]` selectors (`:root` would override every theme); narrow-window rules must be repeated after the overlay. UI text uses formal wording; the Chinese strings are the keys of the `EN` dictionary, so change both together |
| `crates/rlh-gui` | The UI launcher `rlh-gui` (no console window on Windows): starts `rlh serve` in the background if needed and opens `/ui` in an app window, passing the local service token in the URL fragment. Edge on Windows; on Linux it tries Chrome, Chromium, Edge and Brave (Snap builds without a separate profile directory), otherwise the default browser |
| `packaging/linux` | Linux tarball: `build-tarball.sh` builds it; `install.sh` / `uninstall.sh` install and remove it for the current user |
| `crates/rlh-cli` | The `rlh` command line: calls the core directly; `rlh serve` starts the local service |
| `plans/local-plan.json` | Built-in plan (versions, download URLs, checksums, choices and recommendations). Meant to be delivered by the A2A per device later; deployment knowledge is not hard-coded |

Both the CLI and desktop call `Client::register_start`. Only an HTTP success with `status: "code_sent"` and no error may update the pending email and installation ID. A proxy can return a successful HTTP status with an HTML page or no body.

## Commands

```powershell
cargo build
.\target\debug\rlh.exe detect
.\target\debug\rlh.exe options
.\target\debug\rlh.exe deploy --framework lemonade --model qwen3.5-0.8b --backend vulkan
.\target\debug\rlh.exe deploy --framework llamacpp-vulkan --model qwen3.5-0.8b
.\target\debug\rlh.exe status
.\target\debug\rlh.exe stop
.\target\debug\rlh.exe serve          # start the local service, writes daemon.json
.\target\debug\rlh.exe cloud models                      # online models (Radeon Arena endpoint, after sign-in)
.\target\debug\rlh.exe cloud chat "hello"                # test an online model

# Radeon Arena A2A (deployment agent)
.\target\debug\rlh.exe login                                   # needed for the arena commands below: sign in to Radeon Arena in the browser (GitHub or an email code)
.\target\debug\rlh.exe whoami / logout
.\target\debug\rlh.exe login --email you@example.com   # fallback: send a code
.\target\debug\rlh.exe login --code 123456             # verify and save the token
.\target\debug\rlh.exe arena profile                         # the local part of the state file (measured on each request)
.\target\debug\rlh.exe arena run "deploy a coding model"     # end to end: follow-ups → plan → confirm and run each step → report errors to the A2A → report the result
.\target\debug\rlh.exe arena start "…" / answer / issue / result / status / ask
```

Arena credentials are shared with radeon-mcp in `.config/radeon-arena/arena.json` under the user's home folder (mode 0600; local only, never logged). Each A2A conversation is recorded locally in the data folder as `arena-sessions\<conversation id>.jsonl`: append only, one complete record per line (task id, current situation `current_state`, the latest measured system state, the log `log`), the last line wins; read-modify-write is locked, and an interrupted write loses at most the last line. Each log entry has the time, the action, a description of what was done and the result (the A2A reply or error, step done or failed, a new conversation opened; empty while a request is pending), covering every request, every executed step, and rollback, fork, stop and expired-conversation resume. The A2A keeps conversations for 24 hours only, which is the A2A's own business; after expiry ("session not found" or "task not found") the client resends without the task id and attaches this description, and the A2A continues from it without the history being uploaded. Full conversations exist only on this PC. The environment variables `RADEON_ARENA_AGENT_URL` and `RADEON_ARENA_TOKEN` override the address and token.

Data folder: `%LOCALAPPDATA%\RadeonLocalHelper` on Windows, `$XDG_DATA_HOME/RadeonLocalHelper` on Linux (default `~/.local/share/RadeonLocalHelper`, mode 0700), overridable with `RLH_HOME`; it holds `lemonade\<version>`, `llamacpp\<version>\<variant>`, `models`, `logs`, `cache` and `state.json`.

## Conventions

- Processes are always started as program plus argument array, never through a shell.
- Every download is checked against its sha256 and can resume.
- Before running a plan step, if the command contains a huggingface.co URL and this PC cannot reach it, the source is not switched automatically: the local service returns `need_source` and the reachability of the three sites, and the UI (or the terminal for the CLI) asks the user to choose hf-mirror.com (same path, plus `HF_ENDPOINT`), the same file in the same-named ModelScope repository (checked to exist first), or huggingface.co as is; asked once per session. See `crates/rlh-core/src/net.rs`.
- The embedded lemond listens only on 127.0.0.1 with LAN broadcast off, uses ModelScope as its default model source, and keeps models in this program's folder without touching the user's Hugging Face cache.
- Before starting a long-running service, the inheritance flag on this process's standard handles is cleared; otherwise the caller's (terminal's, UI's) output pipes stay held by the service and the caller waits forever.
- Steps from the A2A: in the UI the user confirms the whole plan once, then the steps run in order, stopping to ask on failure, with each fix step confirmed separately; the CLI confirms step by step; steps are never changed, added or dropped. Windows runs them in PowerShell; steps marked `needs_admin` are refused in a non-administrator process with a prompt to do them manually; failure output is redacted (tokens, keys, IPs, user folders) before it goes to the A2A, and each step is retried at most three times.
- The state file sent to the A2A (`state` in each request): the local part (CPU, GPU model and driver, total and free memory, total and free space on the data disk, OS version, HIP SDK / Docker / Python versions, deployed services with their `footprint`) comes from `hw.rs` and the local service list, measured on every request; the current situation (`situation`: framework, model, how far the steps got, step results, errors and fixes) is derived by `arena::advance` from what was sent and received and stored per conversation in `arena-sessions\<conversation id>.jsonl` (append only, with the action log); the notes come from "Notes for Radeon Arena" in Settings. The GPU architecture is looked up from `gpu_ids` (PCI ID → gfx) in the plan; only `1002:1586` (gfx1151) was measured on our own machine, the rest are from public PCI ID data and still to be checked on each card.
- Deployment records: when a finished plan is registered in Local services, `Deployment.record` stores the plan (every command), the A2A's `footprint` (what was created or changed), the steps and fixes that actually ran (command, result, download source) and the server process (PID, name, executable, command line, port); see `arena_api::deployment_record` and `deploy::register_external`. Recorded services stay in the list after they are stopped.
- Local agent tools (`TOOLS` in `agent_api.rs`): `start_deployment` (deploy, also for switching model or framework), `answer_step` (the current step), `ask_arena` (questions and recommendations), `remove_deployment` (remove a whole service or part of it). Removal sends the user's words and `deploy::removal_records()` (all deployment records, without API keys) to the A2A `remove` action; when the removal plan has run, `.../removed` updates the list from the plan's `removes` (`deploy::finish_removal`: services with nothing left are dropped; a service whose process was removed but whose framework or other items remain is marked `service_removed` and stays in the list). There are no buttons or dialogs for this: removal and switching happen in the conversation.
- Online model names are not written into the app or the built-in plan. The list is read from `GET {cloud.base_url}/models` and its first entry is the default (`cloud::models`, `cloud::pick`), so the models can change on the server without a release. The app relies on two things: the OpenAI list format with the default first, and `404` with `error.code` `model_not_found` for a model that is no longer offered; it then re-reads the list and resends the request once with the model that now applies (`local_agent::complete`).

## Packaging

Local packages are for local testing only and are never published:

```powershell
cargo build --release
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\rlh.iss   # writes target\installer\RadeonLocalHelper-Setup-<version>.exe
```

Published packages are built only by GitHub Actions (`.github/workflows/release.yml`):

1. Change the version in `Cargo.toml`, `Cargo.lock` and `installer/rlh.iss`, write a `## <version> (<date>)` section in `CHANGELOG.md` (and the Chinese one in `docs/zh-CN/CHANGELOG.md`), and push to main (pushes to main and pull requests are also built and tested; their packages are only run artifacts).
2. Tag `v<version>` and push the tag: the workflow checks that the tag matches `Cargo.toml`, tests, builds, packages, and creates a GitHub Release with the packages and `.sha256` files; the release notes are the matching section of `CHANGELOG.md`.
3. The website download page takes the packages from that release, checks the SHA-256, puts them under `/downloads/`, and updates the version, sizes and SHA-256 on the page.

The Rust version is pinned in `rust-toolchain.toml` and dependencies follow `Cargo.lock` (`--locked`). The workflow builds the Windows installer (windows-2022) and the Linux tarball (ubuntu-22.04, glibc 2.35, runs on newer distributions).

To try a CI build without packaging locally: download the `installer-windows` / `installer-linux` artifact of an Actions run. For this public repository it can be fetched without signing in from `https://nightly.link/radeon-arena/radeon-local-helper/actions/artifacts/<artifact id>.zip` (artifact ids are listed at `https://api.github.com/repos/radeon-arena/radeon-local-helper/actions/runs/<run id>/artifacts`); unzip and check the `.sha256` before installing.

### Windows

- The installer asks for a language first (Simplified Chinese / English) and shows the terms of use in that language before installing (at compile time `installer/split-terms.ps1` splits `docs/terms-of-use.txt` at the dashed line into an English and a Chinese file); installation continues only after acceptance. The terms are also installed into the program's `docs\` folder, and About in Settings links to the terms, the privacy policy and the source code.
- Per-user install without administrator rights into `%LOCALAPPDATA%\Programs\RadeonLocalHelper`; the folder is added to the user PATH; the Start menu entry "Radeon Deploy Helper" opens the UI (a desktop shortcut is created as well), with further entries for signing in to Radeon Arena (GitHub), the command line, starting the local service, and uninstalling. Upgrades first run `rlh shutdown`, which stops only the old local service; deployed model services keep running. Documents with the old Chinese file names are removed from `docs\` on upgrade.
- Uninstall: runs `rlh stop` first (stops lemond, llama-server and the local service), then removes the program, Start menu entries, PATH entry and uninstall entry; asks whether to delete `%LOCALAPPDATA%\RadeonLocalHelper` (models, engines, logs, state), kept by default; a silent uninstall deletes it only with `/DELETEDATA`. It then asks whether to delete account information and personal settings (the folder list is `UserDataDirs` in `rlh.iss`, currently `%USERPROFILE%\.config\radeon-arena`, shared with radeon-mcp), kept by default; `/DELETEDATA` deletes these too.
- Installer languages: Simplified Chinese uses `installer/ChineseSimplified.isl` (from kira-96/Inno-Setup-Chinese-Simplified-Translation), English uses Inno's built-in `compiler:Default.isl`; Start menu entries and uninstall prompts are in `[CustomMessages]` per language. On a first install (no `settings.json` in the data folder yet) the app's UI language is set to the installer language.

### Linux

- The package `RadeonLocalHelper-<version>-linux-x86_64.tar.gz`: unpack and run `./install.sh`, which shows the terms of use and asks for `y` (`--yes` skips the question); it refuses to run as root.
- The program goes to `~/.local/lib/RadeonLocalHelper`, `rlh` and `rlh-gui` are linked into `~/.local/bin`, the menu entry is `~/.local/share/applications/radeon-deploy-helper.desktop`, and the icon goes to `~/.local/share/icons/hicolor/256x256/apps`. Upgrades run `rlh shutdown` first; deployed model services keep running.
- Uninstall with `~/.local/lib/RadeonLocalHelper/uninstall.sh`: runs `rlh stop`, then removes the program, links and menu entry, and asks whether to delete the data folder and `~/.config/radeon-arena` (kept by default); `--delete-data` / `--keep-data` skip the question.
- The executor uses `bash -lc` as the current user, without a terminal. Steps that need root (marked `needs_admin` in the plan, or containing `sudo` / `pkexec`) run normally when the app runs as root or `sudo -n true` succeeds; otherwise the UI treats them as manual steps and asks the user to paste the command into a terminal and continue. The A2A also puts root commands in their own steps for `executor: bash`.
- The software part of the state file includes `kernel`, `rocm` (`/opt/rocm/.info/version`) and `kfd_access` (whether the current user can read and write `/dev/kfd`).
- The built-in engine packages used by `rlh deploy` are Windows-only; on Linux, deploy through the Assistant.
- Local test package: `cargo build --release && bash packaging/linux/build-tarball.sh <version> target/release dist` (local use only).

## Network proxy

Requests to Radeon Arena, the online models and downloads go through the system proxy (reqwest's `system-proxy` feature: on Windows it reads ProxyServer / ProxyOverride under the registry's `Internet Settings`, the same as Edge; on Linux it reads `https_proxy`, `no_proxy` and similar variables). Clients that talk to local services (Lemonade, llama-server, the local service health check) always use `no_proxy()`.
