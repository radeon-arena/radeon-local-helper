# Local service API (v1)

[中文](zh-CN/local-service-api.md) | English

Front end and back end are separate: all deployment features live in the back end `rlh serve` (the local service), and every front end talks to it over HTTP. A front end can be this program's desktop UI, a client such as Cherry Studio, a VS Code extension or a command line.

## Connecting

- The back end listens only on `127.0.0.1`, on the first free port from 13400 up.
- On start it writes the discovery file `daemon.json` into the data folder and deletes it on exit. The data folder is `%LOCALAPPDATA%\RadeonLocalHelper` on Windows and `~/.local/share/RadeonLocalHelper` on Linux (mode 0700), written `<data folder>` below:

```json
{"url": "http://127.0.0.1:13400", "token": "<random 48 hex digits>", "pid": 1234, "version": "0.3.0", "api_version": "1"}
```

- Every request except `GET /api/v1/health` must carry `Authorization: Bearer <token>`, otherwise it gets 401.
- Front ends should call from their main process (an Electron main process, an extension host), not from a web renderer; the back end does not enable CORS.
- If the discovery file is missing or health does not answer, a front end may start `rlh serve` itself (`rlh.exe serve` on Windows, hidden window) and read the discovery file again.

## Endpoints

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/health` | No token. `{"status":"ok","service":"RadeonLocalHelper","version":..,"api_version":"1"}` |
| GET | `/api/v1/hardware` | System, CPU, memory and GPUs (vendor ID, device ID, driver version) |
| GET | `/api/v1/options` | Choices and models for the built-in paths (Lemonade, llama.cpp), from the built-in plan, with `recommended` and `status` (`supported` / `coming`). The UI no longer has this page; the CLI and other front ends can still use it |
| POST | `/api/v1/deployments` | Start a deployment; returns `202 {"job_id": ...}` at once. Body below |
| GET | `/api/v1/deployments` | Deployed services with `base_url`, `served_model`, `running`. Services deployed in the Assistant have `source: "arena"`, `label` (framework name), `api_key` (if any), `process` (name of the process that held the port at registration), `record` (deployment record, see below), and `pid` 0 |
| DELETE | `/api/v1/deployments/{framework}` | Stop a deployment; `all` stops everything. For Assistant services (`arena-<port>`) the listening process is found by port and ended only if its name matches the one registered; recorded services stay in the list after stopping (engine and model files remain and can be removed later in the Assistant), unrecorded ones are dropped |
| GET | `/api/v1/jobs/{id}` | Full job: `status` (running / succeeded / failed), `events`, `progress`, `result`, `error` |
| GET | `/api/v1/jobs/{id}/events` | SSE: replays past steps and logs, then streams live events; ends with a `done` event carrying the same content |
| POST | `/api/v1/shutdown` | Stop the back end (deployed inference services keep running) |
| POST | `/api/v1/cloud/chat` | `{message, model?}`: one message to an online model, returns `{model, reply}`; requires sign-in |
| GET | `/api/v1/cloud/account` | Online model status: `signed_in` (signed in to Radeon Arena), `key_source` (arena / env), `cloud` (address, troubleshooting model), `models` (available online models). No credentials are returned |

Deployment request:

```json
{"framework": "lemonade", "model": "qwen3.5-0.8b", "backend": "vulkan", "port": null}
```

- `framework`: `lemonade` (recommended), `llamacpp-vulkan`, `llamacpp-cpu`; see `/options` for the valid values.
- `backend`: Lemonade path only, `vulkan` / `rocm` / `cpu` / `auto`, default `vulkan`.
- An invalid request returns 400; 409 if a deployment job is already running (one at a time).

SSE event data (`event: event`):

```json
{"type": "step", "data": "Download model Qwen3.5 0.8B (trial)"}
{"type": "log", "data": "Model already present and verified, skipping download"}
{"type": "progress", "data": {"what": "model", "done": 1048576, "total": 558772480}}
```

On failure, the job's `diagnosis` holds the cause and fix steps from the online model (the plan's `cloud.assistant_model`, currently DeepSeek-V4-Flash); empty when not signed in.

On success `result.deployment.base_url` is the OpenAI-compatible address (for example `http://127.0.0.1:13405/v1`), `served_model` the model name; any non-empty string works as the API key.

## Sign-in (required)

Users sign in to Radeon Arena with GitHub (the radeon-arena organization's OAuth app) and this PC receives an Arena device credential, shared with radeon-mcp in `.config/radeon-arena/arena.json` under the home folder (`%USERPROFILE%\.config\radeon-arena\arena.json` on Windows, `~/.config/radeon-arena/arena.json` on Linux).

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/login` | `{agent_url, signed_in, app_session, detail?}`. `app_session` means the user confirmed sign-in in the UI (the Arena credential is shared with the CLI and radeon-mcp and may already exist; the UI still shows the sign-in page on first open, after sign-out or after reinstalling); `detail.user.display_name` is the GitHub user name. When Arena is unreachable, the answer is based on the local credential with `offline: true` |
| POST | `/api/v1/login` | Start GitHub sign-in; returns `{verification_uri, user_code, expires_in}`. The front end opens `verification_uri` in the system browser (straight to GitHub when not signed in to Arena); after the user clicks Authorize the back end finishes on its own, so just poll `GET /api/v1/login` |
| POST | `/api/v1/login/continue` | Enter the UI with the Arena account already signed in on this PC (writes `app_session`); also written when GitHub authorization completes |
| DELETE | `/api/v1/login` | Sign out: revoke this PC's authorization at Arena and delete the local credential (radeon-mcp is signed out too) |
| POST | `/api/v1/login/email`, `/api/v1/login/verify` | Fallback: email code sign-in |

When not signed in, `POST /api/v1/deployments` and every `/api/v1/arena/*` return 401 `{"error":{"code":"login_required",...}}` so the front end can lead to sign-in. Detecting hardware, viewing options and deployed services, and stopping services do not need sign-in. A revoked credential also gets 401; if Arena is briefly unreachable, the local credential is accepted so local models can still be deployed offline.

## Online models

Online models are provided by Radeon Arena at `https://radeon-arena.com/api/llm/v1` (OpenAI compatible, provided by partner AMD RadeonCloud; currently `DeepSeek-V4-Flash`, with `Qwen3.8-27B` still available for older versions). Once the user is signed in (`/api/v1/login`), this program calls it with the sign-in credential; no separate key is requested. It is used for online troubleshooting when a built-in deployment fails (the plan's `cloud.assistant_model`). The credential is never handed to Lemonade or other programs.

For development, the environment variable `RLH_RC_KEY` can supply a gateway key directly.

## Radeon Arena A2A endpoints

All require sign-in. Each call is forwarded to the Radeon Arena A2A and waits for the result, which can take a minute or two. The response is `{session_id, state, schema, summary, steps, fixes, result}`: `schema` is the A2A reply type, `result` the raw data part.

| Method | Path | Description |
|---|---|---|
| POST | `/api/v1/arena/guided` | Optional `{need}` (the user's first message). Starts a guided deployment: calls the A2A with the state file and the need, and returns framework recommendations `radeonrun.options/v1` (`stage: framework`) |
| POST | `/api/v1/arena/sessions/{sid}/choose` | `{stage, choice}`: answer the current step. `choice` is the user's own words: a recommended option, something else, a preference or a question; it is passed to the A2A unchanged and not checked or limited locally. Returns the next recommendations (`stage: model`, or `framework` again if the user asked a question) or a plan `radeonrun.plan/v1` |
| POST | `/api/v1/arena/sessions` | `{need}`: state the whole need and get a plan directly (not guided) |
| POST | `/api/v1/arena/sessions/{sid}/answer` | `{text}`: answer follow-up questions, ask to change the plan, ask about it |
| POST | `/api/v1/arena/sessions/{sid}/execute` | `{confirm:true, from?, source?}`: run the whole plan of this session in the background, starting from step `from` (a plan step id; default the first). The local agent supervises it (see below). Returns the execution view. One execution at a time (409 if another task is running) |
| GET | `/api/v1/arena/sessions/{sid}/execution` | Execution view: `{status: running/waiting/done/failed/stopped, purpose: deploy/remove, steps:[{id, title, state, fix_for?, progress, output, seconds?}], log:[{at, who: agent/arena/run/user, text}], waiting?, fix, finish}`. `waiting` is what the user must do: `{kind:"source", reachable}` (pick a download source), `{kind:"manual", step_id, title, run, reason}` (a step without a command, or one that needs admin/sudo), `{kind:"decision", step_id, note}` (the latest Radeon Arena reply is in `fix`). `finish` is the result of registering the service (deploy) or updating Local services (remove) |
| POST | `/api/v1/arena/sessions/{sid}/execution/answer` | `{kind, value}` with `kind` equal to `waiting.kind`. `source`: `huggingface` / `hf-mirror` / `modelscope` (anything else stops). `manual`: `done` / `skip` / `stop`. `decision`: `retry` / `done` (the step is done, continue) / `skip` / `stop` / `fix:<fix id>` (the user confirmed running that fix) / `{answer: "text"}` (answers Radeon Arena's questions) |
| POST | `/api/v1/arena/sessions/{sid}/execution/stop` | Stop: the running command is ended together with its child processes (Windows `taskkill /T`, Linux the process group) |
| POST | `/api/v1/arena/sessions/{sid}/steps/{step_id}/run` | `{confirm:true, source?}`: run on this PC a step the A2A sent in this session (referenced by step_id only; arbitrary commands are not accepted). Failures are reported to the A2A automatically and a `fix` is returned. If the command downloads from huggingface.co, this PC cannot reach it and no `source` was given, nothing runs and the reply is `{ok:false, need_source:true, reachable:[{host, ok}]}` (reachability of huggingface.co, hf-mirror.com and modelscope.cn); the UI asks the user and resends with `source` (`huggingface` / `hf-mirror` / `modelscope`) |
| POST | `/api/v1/arena/sessions/{sid}/issue` | Report a step's error by hand |
| POST | `/api/v1/arena/sessions/{sid}/register` | After the plan has run, register the `endpoint` from this session's A2A plan in Local services (the address comes only from the plan, never from the front end, and must be local), together with the deployment record `record`: the plan (every command), `footprint` (what the plan created or changed, as listed by the A2A), `executed` (steps and fixes that actually ran: command, success, download source) and the server process (PID, process name, executable, command line, port). Returns `{deployment, running}` |
| POST | `/api/v1/arena/sessions/{sid}/removed` | After a removal plan has run, update Local services from the plan's `removes`: removed items are dropped from the record; a service whose process was removed but which still has other items is marked `service_removed`; a service with nothing left is dropped from the list. Returns `{removed_from_list: [services]}` |
| POST | `/api/v1/arena/sessions/{sid}/result` | `{success, note}`: end the session and report the result |
| GET | `/api/v1/arena/sessions/{sid}` | Session status |
| POST | `/api/v1/arena/ask` | `{question}`: ask a question. The UI has no separate "ask" entry; the local agent calls this (`ask_arena`) when appropriate |
| GET | `/api/v1/arena/profile` | The local part of the state file (hardware and software versions, memory, disk, running services), including `client.executor` (powershell / bash: plan commands are run unattended, one by one, by this program) |

## Settings and the local agent

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/settings` | `{language, agent_llm, default_llm, effective, version}` (`version` is the program version). `agent_llm` is the user's own model (BYOK): `{base_url, model, has_key, key_hint}`, with only the last four characters of the key; `null` means the Radeon Arena online model. `effective` is the model in use |
| PUT | `/api/v1/settings` | `{language?: "zh"\|"en", agent_llm?: {base_url, model, api_key?} \| null}`. An empty `api_key` with an unchanged address keeps the saved key; `agent_llm: null` switches back to the Radeon Arena online model. The language also sets the `language` sent to the A2A |
| POST | `/api/v1/settings/test` | Test a model configuration `{base_url, model, api_key?}` without saving; with no body, tests the configuration in use. Returns `{ok, reply, models, seconds}` or `{ok: false, error}` |
| POST | `/api/v1/agent/chat` | Assistant conversation: `{session_id?, message, action?}`. The local agent (a model with tools) decides which A2A step the message is for (deploy or switch `start_deployment` / remove `remove_deployment` / answer the current step `answer_step` / ask `ask_arena`) or answers briefly itself; the local service calls the A2A with the user's exact words, which the model cannot rewrite, at most once per turn. `action: "choose"` means the user clicked an option on a recommendation card and goes straight to the current A2A step without the model. Returns `{session_id, reply, cards, arena_session_id, stage, agent, notice}`: `cards` are the A2A replies (same format as `/arena/*`), and running, registering and reporting still go through `/arena/sessions/{arena_session_id}/...`; when the model is unavailable the A2A is called according to the session state and `notice` says why. `reply` is the sentence or two shown above the result (it does not mention cards or repeat the result); it is empty when the A2A returns a plain answer (`radeonrun.answer/v1`). Requests for model or framework recommendations (with no session in progress) are handled as questions |

Conversation operations (conversations are saved in `<data folder>/conversations/<id>.json`, with a checkpoint before each turn):

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/agent/sessions` | Conversation list `{sessions: [{id, title, updated, turns, forked_from}]}`, most recent first |
| GET | `/api/v1/agent/sessions/{id}` | Whole conversation `{session_id, turns: [{turn, user, reply, cards, notice, agent, rating}], arena_session_id, stage, replay_pending}` |
| DELETE | `/api/v1/agent/sessions/{id}` | Delete a conversation |
| PATCH | `/api/v1/agent/sessions/{id}` | `{title}`: rename |
| POST | `/api/v1/agent/sessions/{id}/restore` | `{turn}`: go back to before this turn, dropping it and everything after; returns the conversation and `restored_message` (what the user said in that turn). Retry = restore, then send the same message |
| POST | `/api/v1/agent/sessions/{id}/fork` | `{turn}`: copy the conversation up to and including this turn into a new one; the original is unchanged |
| POST | `/api/v1/agent/sessions/{id}/feedback` | `{turn, rating: "up"\|"down"\|null}`: helpful, not helpful, or clear; also appended to the local `feedback.jsonl` |

Stopping: the front end just drops the `/agent/chat` or `steps/{id}/run` request. That turn is discarded and not saved; a running command ends with the request and the busy lock is released. A2A sessions cannot be rolled back: after restoring or forking to an earlier point, or after a stop while the A2A was working (`replay_pending: true`), the next message uses a new conversation id and sends the state file as it was at that point, with the rollback, fork or stop noted in the log; the A2A continues from the state file without replaying history. Commands that already ran on this PC are not undone.

The local agent's model is saved in `<data folder>/settings.json` (the key stays on this PC and is not sent to Radeon Arena). Without one, the Radeon Arena online model is used with the sign-in credential. Your own model must support OpenAI tool calling. Troubleshooting advice for failed built-in deployments uses this model too.

## Integration example (Cherry Studio)

Built-in path: the main process reads the discovery file → `GET /options` shows the choices → after the user picks, `POST /deployments` → subscribe to `/jobs/{id}/events` for progress → on success write `base_url` and `served_model` as an OpenAI-compatible provider. If not signed in, go through `/api/v1/login` first; online models are available after sign-in.

Guided deployment (`guided` and `choose`; the UI's Assistant uses this): `POST /arena/guided {"need":"the user's first message"}` (calls the A2A with the state file and the need, returns `radeonrun.options/v1` framework recommendations with a `session_id`) → after the user clicks or types, `POST /arena/sessions/{sid}/choose {"stage":"framework","choice":"the user's words"}` → model recommendations (or framework recommendations again if the user asked a question) → `choose` with `model` → `radeonrun.plan/v1` → after confirmation, call `steps/{id}/run` for each step, with a `fix` returned on failure → `result`. `choice` is passed to the A2A unchanged and not checked or limited locally.

Non-guided, one-shot plan: `POST /arena/sessions` → show follow-up questions and `answer` → show the plan; after the user confirms, call `steps/{id}/run` for each step → on failure show `fix` for the user to choose → `result` when done.

Supervised execution (`execute`; the UI uses this after the user confirms a plan): the local service runs the steps in order and the local agent (the Assistant's model) supervises them. There is no time limit on a step. Every 2 minutes the agent looks at the running step (run time, how much the output and the files named in the command grew since its last look, the recent output) and decides to keep waiting or stop the step together with its child processes. Each time a step finishes, successful or not, the agent is woken to check the result against what the step should do and decides to continue or report it to Radeon Arena (an exit code of 0 with output that contradicts the expectation is reported; a non-zero exit whose output shows the job was done continues). Reports carry the reason, the run time and the start and end of the output. If Radeon Arena returns a fix that needs no admin rights and is not high risk, the agent runs it (at most 2 rounds per step, failed fixes are reported back too) and then retries the step or treats it as done by the fix; it may answer Radeon Arena's questions from facts in the output. Anything else waits for the user (`waiting`). The download source is always the user's choice. If the agent's model is unavailable, a running step is never stopped, a finished step follows its exit code, and only the first safe fix runs. Step commands get the Windows system proxy (`HTTP_PROXY`/`HTTPS_PROXY`, local addresses excluded) unless the service already has proxy variables. `steps/{id}/run` and the CLI have no time limit either unless `timeout_seconds` is given.

## UI

`GET /ui` (no token) returns the embedded single-page UI. The page reads the local service token from the URL fragment `#token=...` (fragments are not sent to the server), stores it in sessionStorage, removes it from the address bar, and sends `Authorization: Bearer` with every request. The launcher `rlh-gui.exe` starts the service and opens `/ui#token=…`. The UI uses only the endpoints above; other front ends (Cherry Studio and others) can do the same.

## Removing and switching

Said in the Assistant, like deploying: the local agent decides whether it is a deployment, a switch or a removal.

- Removal (a whole service, or only the model, only the framework, and so on): calls the A2A with `action: "remove"`, the user's words and all local deployment records (`removal_records`, without API keys). The A2A works out what the user wants removed, asks when it is unclear (for example whether to keep the framework when only the model is mentioned), and returns a removal plan (`radeonrun.plan/v1`, `purpose: "remove"`, with the items to remove in `removes`). The plan runs step by step after confirmation; then `.../removed` updates Local services from `removes` (removed items are dropped from the record; services with nothing left are dropped from the list; a service whose process was removed but which keeps its framework or other items stays in the list, marked `service_removed`), and the result is reported.
- Switching model or framework: handled as a deployment. The state file's `deployments` lists what each service installed (footprint); the A2A uses it to offer reusing the installed framework or model files or reinstalling, and asks whether to keep, stop or remove the old service, and the user chooses.
