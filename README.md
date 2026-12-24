# Radeon Deploy Helper

[![build](https://github.com/radeon-arena/radeon-local-helper/actions/workflows/release.yml/badge.svg)](https://github.com/radeon-arena/radeon-local-helper/actions/workflows/release.yml)
[![release](https://img.shields.io/github/v/release/radeon-arena/radeon-local-helper)](https://github.com/radeon-arena/radeon-local-helper/releases)

English | [中文](README.zh-CN.md)

Deploy a local LLM on your AMD GPU by chatting with it. Tell it what you want to run; it recommends a framework and a model, writes a step-by-step plan, runs the plan on your PC after you approve it, and ends with a local OpenAI-compatible endpoint you can plug into Cherry Studio, VS Code and other clients.

**Status:** beta, version 0.3.2 (2026-12-24). Windows 10/11 64-bit and Linux x86_64. **Beta testers wanted**, especially with Radeon discrete GPUs: see [Beta testing](docs/beta-testing.md).

## What it is and is not

- A desktop app plus a local service (`rlh serve`) on `127.0.0.1`. The plans, fixes and recommendations come from the [Radeon Arena](https://radeon-arena.com) support agent (A2A); the app only runs steps you have approved.
- It recommends, you decide: framework, model, how to run it and where to install are asked before the plan is written.
- Before running, every step shows its command and risk; you authorize the whole plan once. If a step fails, it stops and asks.
- Each deployed service is recorded with what it installed, so you can later say "delete this model but keep the framework" or "switch to vLLM" in the chat.
- **Not** an offline tool: you need a Radeon Arena account (GitHub or email sign-in) and network access.
- **Not yet** for apps such as ComfyUI or Open WebUI: it deploys LLM services that expose an OpenAI-compatible API.
- **Not** an inference engine: it installs and runs existing ones (AMD Lemonade, llama.cpp, vLLM and others).

## Supported frameworks

Radeon Arena recommends and writes plans for these frameworks (the same list is published at `https://radeon-arena.com/a2a/frameworks`). You can still name another tool; the plan then says what is untested.

| Framework | Windows | Linux | Notes |
|---|---|---|---|
| [AMD Lemonade](https://github.com/lemonade-sdk/lemonade) | ✓ | ✓ | AMD's official local LLM server: one installer, llama.cpp on Vulkan or ROCm |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | ✓ | ✓ | GGUF models on Vulkan or ROCm/HIP |
| [Ollama](https://github.com/ollama/ollama) | ✓ | ✓ | |
| [LM Studio](https://lmstudio.ai) | ✓ | ✓ | |
| [vLLM](https://github.com/vllm-project/vllm) | | ✓ | ROCm containers, many concurrent requests |
| [SGLang](https://github.com/sgl-project/sglang) | | ✓ | ROCm containers |
| [Strata](https://github.com/Niko1221/Strata) | ✓ | ✓ | Its own engine for a few large models (Qwen3.8-Flash-Next, Qwen3.6-35B-A3B, Inkling-2-Mini and others); RX 7000/9000, Radeon AI PRO R9700, Strix Halo |
| [Radiance](https://codeberg.org/StillDeadcode/radiance) | | ✓ | AMD-only engine with its own kernels, serving `.rad` model files from one Docker image; RX 9000, Radeon AI PRO R9700, RX 7000, Strix Halo. Which models run differs by GPU family |

## Requirements

- Windows 10 or 11, 64-bit; the app opens in Microsoft Edge.
- Or Linux x86_64 with glibc 2.35 or later (Ubuntu 22.04+); the app opens in Chrome, Chromium, Edge or Brave, otherwise the default browser.
- An AMD Radeon discrete GPU, or Ryzen AI / Strix Halo integrated graphics.

## Install

Download from the [releases page](https://github.com/radeon-arena/radeon-local-helper/releases) or [radeon-arena.com/local-helper](https://radeon-arena.com/local-helper/), and check the file against its `.sha256`.

- **Windows:** run `RadeonLocalHelper-Setup-<version>.exe`, choose a language, accept the terms and pick a folder. It installs for the current user under `%LOCALAPPDATA%\Programs\RadeonLocalHelper` and needs no administrator rights. The installer is not signed yet; if SmartScreen warns, click "More info", then "Run anyway".
- **Linux:** unpack `RadeonLocalHelper-<version>-linux-x86_64.tar.gz` and run `./install.sh` (no root). Uninstall with `~/.local/lib/RadeonLocalHelper/uninstall.sh`.

## Quick start

1. Open "Radeon Deploy Helper" from the Start menu or application menu.
2. The app opens without signing in: Home, Local services and This PC work right away. It asks you to sign in to Radeon Arena the first time you click **One-click deploy** or **Troubleshoot**, or send a message in **Assistant**. Sign in with GitHub or an email code. To use your phone instead, choose **Sign in on another device**, scan the QR code and approve only if the codes match. This signs the helper in on this PC while keeping your browser session on your phone.
3. On **Home**, click **One-click deploy**: it opens a new conversation in **Assistant** and asks for a model (a suggested one, or type any other), then a framework for it; press **OK** at each step, or **None fits? Ask the assistant** and say what you want. Or go to **Assistant** yourself and type anything: "Which models suit this PC?", "Run a coding model on this PC", a question, an error. You can attach screenshots (settings, error messages) by pasting or dropping them into the input box. Then review the plan and run it. For a problem with something already installed, click **Troubleshoot** on Home and describe it.

Steps that need administrator rights: on Windows, run the app as administrator; on Linux, the app pauses and you run the `sudo` command in a terminal (it never types your password).

For email sign-in, wait for the helper to confirm that Radeon Arena sent a code. If the service returns an unexpected response, the helper reports an error and keeps any previous request intact.

By default the Assistant runs on an online model provided by Radeon Arena. In **Settings** you can pick another model from Radeon Arena's list, or use your own OpenAI-compatible service instead; the model must support tool calling, and the API key is stored only on this PC.

From a terminal:

```sh
rlh detect          # hardware the app sees
rlh login           # sign in (opens the browser)
rlh arena run "run a coding model on this PC"   # plan, confirm each step, run
rlh status          # deployed services
```

## Data and privacy

Conversations, run records, settings and downloaded models stay on your computer (`%LOCALAPPDATA%\RadeonLocalHelper` or `~/.local/share/RadeonLocalHelper`). Each request to Radeon Arena carries your words and a state file: hardware and software versions, memory and disk space, deployed services, the current step and its result, and the notes you write in Settings. There is no telemetry. Details: [terms of use](docs/terms-of-use.txt) and the [privacy policy](https://radeon-arena.com/privacy/).

## Documentation

- [Beta testing](docs/beta-testing.md): what to try and how to report
- [Changelog](CHANGELOG.md)
- [Developer guide](docs/development.md): layout, build, packaging, conventions
- [Local service API](docs/local-service-api.md): for front ends such as Cherry Studio
- [Terms of use](docs/terms-of-use.txt)

Chinese versions of these documents are in [docs/zh-CN](docs/zh-CN/).

## Contributing and support

- Bugs and feature requests: [issues](https://github.com/radeon-arena/radeon-local-helper/issues). Read [CONTRIBUTING.md](CONTRIBUTING.md) before a pull request. Issues may be written in English or Chinese.
- Security problems: do not open a public issue; see [SECURITY.md](SECURITY.md).
- Conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## License

MIT, see [LICENSE](LICENSE). The software changes your system (downloads, commands, configuration, sometimes as administrator). It is provided as is, without warranty; you bear the risk. Downloaded models and engines are under their own licenses.
