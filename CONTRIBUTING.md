# Contributing to Radeon Deploy Helper

English | [中文](CONTRIBUTING.zh-CN.md)

Issues and pull requests are welcome: bug fixes, tests, documentation and UI text, GPU identification (`gpu_ids` in `plans/local-plan.json`), and reports from trying it on your AMD machine all help.

What we usually decline, so nobody wastes a week:

- Hard-coding deployment knowledge in the client. Plans and fixes come from the Radeon Arena support agent; the client only runs steps the user approved. To change recommendations or plan content, open an issue describing the case.
- New runtime dependencies, a different UI framework, sweeping reformatting or refactoring. Open an issue to discuss first.
- Special cases for one machine without an explanation of why the general path cannot work.

Issues and pull requests may be written in English or Chinese.

## Set up

You need Rust (the version is pinned in `rust-toolchain.toml`; rustup installs it automatically).

```sh
git clone https://github.com/radeon-arena/radeon-local-helper.git
cd radeon-local-helper
cargo test --release --locked      # all tests should pass
cargo build --release --locked
./target/release/rlh detect        # Windows: .\target\release\rlh.exe detect
```

- It must build and pass the tests on both Windows and Linux; CI (`.github/workflows/release.yml`) runs on windows-2022 and ubuntu-22.04.
- If you change the script in `crates/rlh-server/src/ui.html`, check its syntax before committing: extract the `<script>` contents and run `node --check`.
- UI text: the Chinese strings are the keys of the `EN` dictionary, so change Chinese and English together.
- To debug the UI locally, run `rlh serve` and open it with `rlh-gui`, or see the [developer guide](docs/development.md).

## Before you open a pull request

- One change per pull request; keep unrelated local changes and refactoring separate.
- When behaviour changes, update the docs: the "Unreleased" section of [CHANGELOG.md](CHANGELOG.md) and its Chinese counterpart [docs/zh-CN/CHANGELOG.md](docs/zh-CN/CHANGELOG.md), the [developer guide](docs/development.md), the [local service API](docs/local-service-api.md), and both READMEs (English and Chinese versions of each changed document).
- Commit messages are in English: one line saying what changed and why, in the imperative, for example `Ask the user to pick a download source when huggingface.co is unreachable`.
- Do not commit keys, tokens, personal paths or internal addresses; redact logs and screenshots.
- If you used AI tools, say so in the pull request and confirm that you reviewed every change yourself.

## After you submit

- Maintainers usually reply within a week. Requested changes are explained in the review; if there is no activity for two weeks, feel free to ping the pull request.
- Merged changes ship in the next release. Installers are built only by CI when a `v<version>` tag is pushed; locally built packages are never published.

## Getting help

- Usage problems and bugs: open an [issue](https://github.com/radeon-arena/radeon-local-helper/issues) with your OS, GPU, app version and the output from the UI or `rlh` at the point of failure.
- Security problems must not be reported publicly; see [SECURITY.md](SECURITY.md).
- By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).
