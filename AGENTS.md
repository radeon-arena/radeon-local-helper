# AGENTS.md

Notes for coding agents (and people) working in this repository. The user-facing introduction is [README.md](README.md); the contribution process is [CONTRIBUTING.md](CONTRIBUTING.md).

## What this is

Radeon Deploy Helper: a Rust desktop app and local service, the dedicated deployment client of the Radeon Arena support agent (A2A). Deployment knowledge (recommendations, plans, fixes) comes from the A2A; this repository detects hardware, runs steps the user approved, records deployments, and provides the local service API and the UI. Do not hard-code deployment knowledge in the client.

## Layout

- `crates/rlh-core`: hardware detection (`hw.rs`), A2A client (`arena.rs`), step executor (`agent.rs`), download sources (`net.rs`), deployment records (`deploy.rs`), settings, local agent.
- `crates/rlh-server`: the local service (axum); the UI is the single file `src/ui.html`.
- `crates/rlh-cli`: the `rlh` command line; `crates/rlh-gui`: launcher that opens the UI window.
- `installer/`: Windows installer (Inno Setup); `packaging/linux/`: Linux tarball and install scripts.
- `docs/`: developer guide, local service API, terms of use (English and Chinese); Chinese versions of the docs are in `docs/zh-CN/`.

## Commands

```sh
cargo test --release --locked
cargo build --release --locked
```

If you change the script in `ui.html`, extract the `<script>` contents and run `node --check`.

## Rules

- Must build and pass the tests on Windows and Linux.
- Start processes as program plus argument array, never through a shell; check every download against its sha256.
- The local service listens only on `127.0.0.1` and checks the token on every endpoint; running a step requires the user's confirmation, and only steps the A2A sent in the current session can run.
- Never decide for the user: when something is missing, list the options and let the user choose; when huggingface.co is unreachable, ask the user to pick a download source instead of switching automatically.
- UI text: the Chinese strings are the keys of the `EN` dictionary, so change both languages together; use formal wording; do not expose internal components to users.
- Documentation is English by default with Chinese versions alongside (`*.zh-CN.md`, `docs/zh-CN/`). When behaviour changes, update `CHANGELOG.md` ("Unreleased") and `docs/zh-CN/CHANGELOG.md`, `docs/development.md`, `docs/local-service-api.md`, `README.md`, and their Chinese versions.
- Commit messages in English, one imperative line saying what changed and why.
- Never commit keys, tokens, personal paths, internal addresses or internal machine names.
- Published installers are built only by CI on a `v<version>` tag; change the version in `Cargo.toml`, `Cargo.lock` and `installer/rlh.iss` together.
