# 本地服务接口（API v1）

[English](../local-service-api.md) | 中文

前后端分离：部署能力全部在后端 `rlh serve`（本地服务接口），任何前端只通过 HTTP 调用。前端可以是本程序的桌面界面、Cherry Studio 这类客户端、VS Code 扩展或命令行。

## 连接

- 后端只监听 `127.0.0.1`，默认端口从 13400 起找空闲端口。
- 启动后在数据目录写发现文件 `daemon.json`，退出时删除。数据目录：Windows 为 `%LOCALAPPDATA%\RadeonLocalHelper`，Linux 为 `~/.local/share/RadeonLocalHelper`（权限 0700），下文用 `<数据目录>` 表示：

```json
{"url": "http://127.0.0.1:13400", "token": "<随机 48 位十六进制>", "pid": 1234, "version": "0.3.1", "api_version": "1"}
```

- 除 `GET /api/v1/health` 外，所有请求带 `Authorization: Bearer <token>`，否则返回 401。
- 前端应从主进程（如 Electron 主进程、扩展宿主）调用，不从网页渲染进程直接调用；后端不开 CORS。
- 前端发现文件不存在或 health 不通时，可自行启动 `rlh serve`（Windows 为 `rlh.exe serve`，隐藏窗口），再读发现文件。

## 接口

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/v1/health` | 免 token。`{"status":"ok","service":"RadeonLocalHelper","version":..,"api_version":"1"}` |
| GET | `/api/v1/hardware` | 本机硬件：系统、CPU、内存、显卡（厂商 ID、设备 ID、驱动版本） |
| GET | `/api/v1/options` | 内置部署路径（Lemonade、llama.cpp）的可选方式与模型（来自内置方案，含 `recommended`、`status`：`supported` / `coming`）。图形界面已没有这个页面；命令行和其他前端仍可用 |
| POST | `/api/v1/deployments` | 发起部署，立即返回 `202 {"job_id": ...}`。请求体见下 |
| GET | `/api/v1/deployments` | 已部署服务列表，含 `base_url`、`served_model`、`running`。Assistant 对话里部署的服务带 `source: "arena"`、`label`（框架名）、`api_key`（有的话）、`process`（登记时占用端口的进程名）、`record`（部署记录，见下），`pid` 为 0 |
| DELETE | `/api/v1/deployments/{framework}` | 停止某个部署；`all` 表示全部。Assistant 部署的服务（`arena-<端口>`）按端口找监听进程，只有进程名与登记时一致才结束；有部署记录的停止后仍留在列表里（引擎和模型文件还在，之后可以在 Assistant 里移除），没有记录的从列表去掉 |
| GET | `/api/v1/jobs/{id}` | 任务全貌：`status`（running / succeeded / failed）、`events`、`progress`、`result`、`error` |
| GET | `/api/v1/jobs/{id}/events` | SSE：先回放已有步骤和日志，再推实时事件；结束时发 `done` 事件，内容同上 |
| POST | `/api/v1/shutdown` | 关闭后端（已部署的推理服务继续运行） |
| POST | `/api/v1/cloud/chat` | `{message, model?}` 问在线模型一句话，返回 `{model, reply}`；需已登录。不带 `model` 时用当前生效的在线模型（见[在线模型](#在线模型)） |
| GET | `/api/v1/cloud/account` | 在线模型状态：`signed_in`（即是否已登录 Radeon Arena）、`key_source`（arena / env）、`cloud`（地址）、`models`（Radeon Arena 提供的在线模型，每次调用都向它重读；未登录或读不到时为 `null`，原因在 `models_error`）、`model`（当前生效的在线模型）。不返回凭据 |

部署请求：

```json
{"framework": "lemonade", "model": "qwen3.5-0.8b", "backend": "vulkan", "port": null}
```

- `framework`：`lemonade`（推荐）、`llamacpp-vulkan`、`llamacpp-cpu`；取值以 `/options` 为准。
- `backend`：仅 Lemonade 路径用，`vulkan` / `rocm` / `cpu` / `auto`，默认 `vulkan`。
- 请求不合法返回 400；已有部署任务在跑返回 409（同一时间只跑一个部署任务）。

SSE 事件（`event: event`）的 data：

```json
{"type": "step", "data": "下载模型 Qwen3.5 0.8B（试跑用）"}
{"type": "log", "data": "模型 已存在且校验通过，跳过下载"}
{"type": "progress", "data": {"what": "模型", "done": 1048576, "total": 558772480}}
```

失败时任务里的 `diagnosis` 是本地 Agent 的模型（用户自带的模型，否则是当前生效的 Radeon Arena 在线模型）给出的原因和处理步骤；没有可用模型时（例如未登录）为空。

成功后 `result.deployment.base_url` 即 OpenAI 兼容地址（如 `http://127.0.0.1:13405/v1`），`served_model` 为模型名，API Key 填任意非空字符串。

## 登录

调用 Radeon Arena 的操作才需要登录。图形界面不登录也能打开，第一次用到时弹出登录框（一键部署、故障排查、在 Assistant 里发消息）。

用户登录 Radeon Arena（GitHub 或邮箱验证码），经 Arena 的 OAuth 2.0 设备授权后，本机拿到 Arena 设备凭据。凭据与 radeon-mcp 共用用户目录下的 `.config/radeon-arena/arena.json`（Windows 为 `%USERPROFILE%\.config\radeon-arena\arena.json`，Linux 为 `~/.config/radeon-arena/arena.json`）。

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/v1/login` | `{agent_url, signed_in, app_session, device_login, detail?}`；`app_session` 表示用户已在图形界面里确认登录（Arena 凭据与命令行、radeon-mcp 共用，可能早就存在；确认前图形界面按未登录处理，登录框里提供“使用此账户继续”）；`detail.user.display_name` 为账户的显示名。`device_login` 是最近一次用 `POST /api/v1/login` 发起的窗口登录的状态：`""`（还没发起过）、`pending`、`done`、`denied`（用户点了拒绝）、`failed`（已过期或连不上 Arena）。连不上 Arena 时按本机凭据给出并带 `offline: true` |
| POST | `/api/v1/login` | 发起窗口登录（Arena 的 OAuth 2.0 设备授权，RFC 8628），返回 `{verification_uri, user_code, expires_in}`；前端打开 `verification_uri`，没登录 Arena 的用户先到它的登录页（GitHub 或邮箱验证码），再点“授权”或“拒绝”。后台自动完成，轮询 `GET /api/v1/login`，直到 `signed_in` 和 `app_session` 为 true，或 `device_login` 为 `denied`、`failed` |
| POST | `/api/v1/login?qr=true` | 发起同一设备授权流程，前端无需打开弹窗。回复增加 `qr`，每行是等长的字符串（1 为黑，0 为白）。绘制时四周保留四个模块的白边，显示 `user_code` 供核对，按上面的方式轮询。二维码里只放本机所连 Radeon Arena 的设备授权页（默认 `https://radeon-arena.com/device`，`RADEON_ARENA_AGENT_URL` 指向别处时跟着变），带确认码时必须与本次请求一致；其他地址返回 502。 |
| POST | `/api/v1/login/continue` | 在图形界面里确认使用本机已登录的 Arena 账户（写入 `app_session`）；本机没有有效凭据时返回 401。窗口登录、邮箱验证码登录完成时也会写入 |
| DELETE | `/api/v1/login` | 退出登录：在 Arena 撤销本机授权并删本机凭据（radeon-mcp 同时退出） |
| POST | `/api/v1/login/email`、`/api/v1/login/verify` | 邮箱验证码登录，两步：`/login/email {email}` 仅在 Arena 确认发码后返回 `status: "code_sent"`，未确认时返回 400 并保留之前的验证请求。`/login/verify {code}` 完成登录并写入 `app_session`；出错返回 400 |

未登录时，`POST /api/v1/deployments`、`POST /api/v1/agent/chat`、`POST /api/v1/cloud/chat`、`POST /api/v1/login/continue` 和全部 `/api/v1/arena/*` 返回 401 `{"error":{"code":"login_required",...}}`，前端据此引导登录。检测硬件、查看选项和已部署服务、停止服务、设置、读已保存的对话不需要登录。后端只看 Arena 凭据是否有效，不看 `app_session`。同一段对话还在处理上一句话时，`POST /api/v1/agent/chat` 返回 409。凭据被撤销时同样返回 401；一时连不上 Arena 则凭本机凭据放行，离线也能部署本地模型。

## 在线模型

在线模型由 Radeon Arena 提供：`https://radeon-arena.com/api/llm/v1`（OpenAI 兼容，由合作方 AMD RadeonCloud 提供）。用户只要登录 Radeon Arena（`/api/v1/login`），本程序就用登录凭据调用，不再单独申请或填写 Key。用户没有配置自己的模型时，本地 Agent 用它，内置部署失败时的在线排障也用它。凭据不交给 Lemonade 或其他程序。

提供哪些模型由 Radeon Arena 决定，本程序和方案文件里都不写模型名。程序从该地址的 `GET /models` 读取列表：第一个是 Radeon Arena 的默认模型，程序就用它；用户也可以在设置里选列表中的另一个（`arena_model`）。列表在内存里保留十分钟；打开设置时会重读（`GET /api/v1/cloud/account`），Radeon Arena 回复所用模型已不提供（`model_not_found`）时也会立刻重读，并换成现在该用的模型把请求重发一次。用户选的模型不在列表里了，就改用默认模型。列表还没读到时，请求里不带模型名，由 Radeon Arena 用它的默认模型。0.3.1 及更早的版本内置了模型名 `DeepSeek-V4-Flash`，按这个名字调用。

开发调试可用环境变量 `RLH_RC_KEY` 直接给网关 Key 覆盖。

## Radeon Arena A2A 接口

都需要登录。每次调用都转给 Radeon Arena A2A 并等到出结果，可能要一两分钟。返回 `{session_id, state, schema, summary, steps, fixes, result}`：`schema` 是 A2A 回复类型，`result` 是原始数据部件。

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/api/v1/arena/guided` | 可带 `{need}`（用户第一句话，可省略）。开始分步部署：带状态文件和 need 调用 A2A，返回框架推荐 `radeonrun.options/v1`（`stage: framework`） |
| POST | `/api/v1/arena/sessions/{sid}/choose` | `{stage, choice}`：回答当前一步。`choice` 是用户原话，可以是推荐里的、推荐以外的、偏好或提问，原样用来调用 A2A，本地不校验、不限制。返回下一步推荐（`stage: model`，用户提问时可能再次返回 `framework`）或方案 `radeonrun.plan/v1` |
| POST | `/api/v1/arena/sessions` | `{need}`：一次说完需求直接要方案（不分步） |
| POST | `/api/v1/arena/sessions/{sid}/answer` | `{text}`：回答追问、要求改方案、追问问答 |
| POST | `/api/v1/arena/sessions/{sid}/steps/{step_id}/run` | `{confirm:true, source?}`：在本机执行 A2A 在本会话下发过的某一步（只能按 step_id 引用，不能提交任意命令）。失败时自动报给 A2A，返回 `fix`。命令要从 huggingface.co 下载而本机连不上、又没带 `source` 时不执行，返回 `{ok:false, need_source:true, reachable:[{host, ok}]}`（huggingface.co、hf-mirror.com、modelscope.cn 各自能否连接），由界面请用户选后带 `source`（`huggingface` / `hf-mirror` / `modelscope`）重发 |
| POST | `/api/v1/arena/sessions/{sid}/issue` | 手动报告某步的报错 |
| POST | `/api/v1/arena/sessions/{sid}/register` | 方案执行完后，把本会话 A2A 方案里的 `endpoint` 登记进本地服务（地址只取自方案，不接受前端传入；只接受本机地址），同时写入部署记录 `record`：方案（每步命令）、`footprint`（A2A 列出的方案创建或改动的东西）、`executed`（实际执行过的步骤和修复：命令、是否成功、下载源）、服务进程（PID、进程名、可执行文件、命令行、端口）。返回 `{deployment, running}` |
| POST | `/api/v1/arena/sessions/{sid}/removed` | 移除方案执行完后按方案里的 `removes` 更新本地服务：记录里去掉已移除的项目，服务进程移除了但还留着别的东西的记 `service_removed`，什么都不剩的服务从列表去掉。返回 `{removed_from_list: [服务]}` |
| POST | `/api/v1/arena/sessions/{sid}/result` | `{success, note}`：结束会话并反馈结果 |
| GET | `/api/v1/arena/sessions/{sid}` | 查询会话状态 |
| POST | `/api/v1/arena/ask` | `{question}`：提问。图形界面没有单独的“提问”入口，由本地 Agent 判断后调用（`ask_arena`） |
| GET | `/api/v1/arena/profile` | 状态文件里的本机部分（软硬件版本型号、内存、磁盘、已在运行的服务）。含 `client.executor`（powershell/bash，表示方案命令由本程序无人值守逐条执行）|

## 设置与本地 Agent

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/v1/settings` | `{language, agent_llm, arena_model, arena_models, default_llm, effective, version}`（`version` 是程序版本）。`agent_llm` 是用户自带的模型（BYOK）：`{base_url, model, has_key, key_hint}`，Key 只返回末尾 4 位；`null` 表示用 Radeon Arena 在线模型。`arena_models` 是上次从 Radeon Arena 读到的在线模型列表（还没读过为 `null`；本接口不读，`GET /api/v1/cloud/account` 会读）。`arena_model` 是用户在列表里选的模型，`null` 表示用 Radeon Arena 的默认模型。`default_llm` 是该默认模型的 `{base_url, model}`（列表的第一个；还没读过时 `model` 为 `null`）。`effective` 是当前生效的模型 |
| PUT | `/api/v1/settings` | `{language?: "zh"\|"en", agent_llm?: {base_url, model, api_key?} \| null, arena_model?: string}`。`api_key` 为空且地址没变时沿用已保存的 Key；`agent_llm: null` 改回 Radeon Arena 在线模型。`arena_model` 选列表里的一个在线模型，`""` 改回 Radeon Arena 的默认模型；不在列表里的名字返回 400。语言同时决定发给 A2A 的 `language` |
| POST | `/api/v1/settings/test` | 测试一个模型配置（不保存）：自带模型带 `{base_url, model, api_key?}`，Radeon Arena 在线模型带 `{arena_model}`（`""` 为它的默认模型）；不带请求体测试当前生效的配置。返回 `{ok, reply, model, models, seconds}`（`model` 是实际回答的模型）或 `{ok: false, error}` |
| POST | `/api/v1/agent/chat` | Assistant 对话：`{session_id?, message, action?, images?}`。`images` 是截图列表 `{media_type, data, name?, thumb?}`（`image/png`、`image/jpeg`、`image/webp` 或 `image/gif`；`data` 为 base64，不带 `data:` 前缀；最多 4 张、每张不超过 5 MB；请求体上限 32 MB）：随这一轮调用 A2A 时作为文件部件发出，对话里只保存 `thumb`（小的 `data:image/...` 缩略图，不超过 64 KB），在这一轮的 `images` 里返回。附了图时 `message` 可以为空。本地模型看不到图；它想自己回答时改为直接调用 A2A。本地 Agent（带工具的模型）判断这句话调用 A2A 的哪一步（开始部署或更换 `start_deployment` / 移除 `remove_deployment` / 回应当前这一步 `answer_step` / 提问 `ask_arena`），或者自己简短回答；本地服务用用户原话调用 A2A，模型改写不了，一轮最多调用一次 A2A。`action: "choose"` 表示点了推荐卡片上的选项，不经模型直接调用 A2A 的当前这一步；`action: "get_plan"` 是首页“一键部署”按钮（会新开一段对话），不经模型直接开始分步部署，先模型后框架：Radeon Arena 先推荐适合本机的模型，再推荐能跑所选模型的框架，最后出方案。返回 `{session_id, reply, cards, arena_session_id, stage, agent, notice}`：`cards` 是 A2A 的回复（格式同 `/arena/*`），之后的执行、登记、反馈仍走 `/arena/sessions/{arena_session_id}/...`；模型不可用时按会话状态直接调用 A2A，并在 `notice` 里说明原因。`reply` 是显示在结果上方的一两句话（不提“卡片”、不重复结果内容）；A2A 返回的是纯回答（`radeonrun.answer/v1`）时 `reply` 为空。请求推荐模型或框架（没有进行中的会话时）按提问处理 |

对话操作（会话保存在 `<数据目录>/conversations/<id>.json`，每轮开始前存一个检查点）：

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/v1/agent/sessions` | 历史对话列表 `{sessions: [{id, title, updated, turns, forked_from}]}`，最近的在前 |
| GET | `/api/v1/agent/sessions/{id}` | 整段对话 `{session_id, turns: [{turn, user, reply, cards, notice, agent, rating}], arena_session_id, stage, replay_pending}` |
| DELETE | `/api/v1/agent/sessions/{id}` | 删除对话 |
| PATCH | `/api/v1/agent/sessions/{id}` | `{title}`：重命名对话 |
| POST | `/api/v1/agent/sessions/{id}/restore` | `{turn}`：回到这一轮之前，这一轮和之后的都去掉，返回整段对话和 `restored_message`（这一轮用户说的话）。重试 = 恢复后用同一句话再发 |
| POST | `/api/v1/agent/sessions/{id}/fork` | `{turn}`：把到这一轮为止（含回应）复制成新对话，原对话不变 |
| POST | `/api/v1/agent/sessions/{id}/feedback` | `{turn, rating: "up"\|"down"\|null}`：点赞、点踩、取消，同时追加到本机 `feedback.jsonl` |

停止：前端断开 `/agent/chat` 或 `steps/{id}/run` 的请求即可。对话这一轮作废，不保存；正在执行的命令进程会随请求结束，忙碌锁也会释放。A2A 的会话不能回退：恢复或分叉到更早的位置后，或者在 A2A 处理中被停止后（`replay_pending: true`），下一句话会用一个新的对话编号，带上回退点那一刻的状态文件发给 A2A，日志里记下回退、分叉或停止；A2A 按状态文件接着聊，不重放历史，不多等。本机上已经执行的命令不会撤销。

本地 Agent 的模型保存在 `<数据目录>/settings.json`（Key 只存本机，不发给 Radeon Arena）。没配置时用 Radeon Arena 在线模型（登录凭据；用哪个见[在线模型](#在线模型)）。自带模型必须支持 OpenAI 工具调用。内置部署失败时的排障建议也用这个模型。

## 接入示例（以 Cherry Studio 为例）

内置路径：主进程读发现文件 → `GET /options` 展示选项 → 用户选择后 `POST /deployments` → 订阅 `/jobs/{id}/events` 显示进度 → 成功后把 `base_url` 和 `served_model` 写成一个 OpenAI 兼容提供方。未登录时先走 `/api/v1/login`；登录后在线模型自动可用。

分步部署（`guided` 和 `choose`，图形界面 Assistant 的部署对话就走这条）：`POST /arena/guided {"need":"用户第一句话"}`（带状态文件和需求调用 A2A，返回 `radeonrun.options/v1` 框架推荐，带 `session_id`）→ 用户点选或自由输入后 `POST /arena/sessions/{sid}/choose {"stage":"framework","choice":"用户原话"}` → 返回模型推荐（或在用户提问时重新给出框架推荐）→ `choose` 选 `model` → 返回 `radeonrun.plan/v1` → 确认后逐步调 `steps/{id}/run`，失败时返回 `fix` → `result`。`choice` 原样用来调用 A2A，本地不校验、不限制。

不分步、一次要方案时：`POST /arena/sessions` → 展示追问并 `answer` → 展示方案，用户逐步确认后调 `steps/{id}/run` → 失败时展示 `fix` 让用户选 → 完成后 `result`。

## 图形界面

`GET /ui`（不需要 token）返回内嵌的单页界面；页面从 URL 片段 `#token=...` 读取本地服务 token（片段不发给服务器），存 sessionStorage 后从地址栏抹掉，之后所有请求都带 `Authorization: Bearer`。启动器 `rlh-gui.exe` 负责拉起服务并打开 `/ui#token=…`。界面只用上面这些接口，其他前端（Cherry Studio 等）同样可以只调接口。


## 移除和更换

和部署一样在 Assistant 里说：本地 agent 判断是部署、更换还是移除。
- 移除（整个服务，或只移除模型、只移除框架等）：调用 A2A `action: "remove"`，带用户原话和本机全部部署记录（`removal_records`，不含 API Key）。A2A 判断用户要移除什么，不清楚就问（比如只说删模型时问框架留不留），再给移除方案（`radeonrun.plan/v1`，`purpose: "remove"`，`removes` 列出要移除的项目）。方案逐步确认执行，执行完调用 `.../removed`：按 `removes` 更新本地服务（记录里去掉已移除的项目；什么都不剩的服务从列表去掉；服务进程移除了但还留着框架等东西的仍留在列表里，记 `service_removed`），再提交结果。
- 换模型或换框架：按部署处理；状态文件 `deployments` 带每个服务装了什么（footprint），A2A 据此提出复用已装的框架或模型文件还是重新安装，并问旧服务保留、停止还是移除，由用户选。
