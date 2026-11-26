// 只看界面外观：在页面里用假数据替换登录和接口返回，截各页面（不需要真的登录、不执行命令、不调用在线模型）。
// 用法：node installer/test-ui-look.mjs（需本地服务在运行）；截图在 %TEMP%\alh-look-*.png
import { spawn } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
const d = JSON.parse(readFileSync(join(process.env.LOCALAPPDATA, "AMDLocalLLMHelper", "daemon.json"), "utf8"));
const edge = join(process.env["ProgramFiles(x86)"], "Microsoft", "Edge", "Application", "msedge.exe");
const out = process.env.TEMP;
const W = 1280, H = 800;
const p = spawn(edge, ["--headless=new", "--disable-gpu", "--remote-debugging-port=9334", `--user-data-dir=${join(out, "alh-edge-look")}`, `--window-size=${W},${H}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws;
for (let i = 0; i < 40 && !ws; i++) { await sleep(250); try { const t = await (await fetch("http://127.0.0.1:9334/json")).json(); const pg = t.find((x) => x.type === "page"); if (pg) ws = new WebSocket(pg.webSocketDebuggerUrl); } catch {} }
await new Promise((r) => ws.addEventListener("open", r));
let id = 0; const pend = new Map();
ws.addEventListener("message", (m) => { const x = JSON.parse(m.data); if (x.id && pend.has(x.id)) { pend.get(x.id)(x); pend.delete(x.id); } });
const cdp = (method, params = {}) => new Promise((r) => { const i = ++id; pend.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const js = async (expr) => (await cdp("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true })).result?.result?.value;
const shot = async (name) => { const r = await cdp("Page.captureScreenshot", { format: "png" }); writeFileSync(join(out, name), Buffer.from(r.result.data, "base64")); console.log("shot", name); };
await cdp("Page.enable"); await cdp("Runtime.enable");
await cdp("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: 1, mobile: false });
const mock = (login) => `{const f=window.fetch;const J=(v)=>Promise.resolve(new Response(JSON.stringify(v),{status:200,headers:{"Content-Type":"application/json"}}));
window.fetch=(u,o)=>{u=String(u);const m=(o&&o.method)||"GET";
 if(u.endsWith("/api/v1/login"))return J(m==="POST"?{user_code:"ABCD-1234",verification_uri:"https://github.com/login/device",expires_in:5}:${JSON.stringify(login)});
 if(u.endsWith("/api/v1/deployments")&&m==="GET")return J({deployments:[{framework:"lemonade",base_url:"http://127.0.0.1:13405/v1",served_model:"Qwen3.5-0.8B-GGUF",port:13405,running:true}]});
 if(u.endsWith("/api/v1/cloud/account"))return J({cloud:{base_url:"https://radeon-arena.com/api/llm/v1"},models:["Qwen3.8-27B"]});
 return f(u,o);};}`;
const open = async (login) => {
  const s = await cdp("Page.addScriptToEvaluateOnNewDocument", { source: mock(login) });
  await cdp("Page.navigate", { url: "about:blank" }); await sleep(300);
  await cdp("Page.navigate", { url: `${d.url}/ui#token=${d.token}` }); await sleep(2500);
  await cdp("Page.removeScriptToEvaluateOnNewDocument", { identifier: s.result.identifier });
};
await open({ signed_in: false }); await shot("alh-look-login.png");
await js(`window.open=(...a)=>{window.__popup=a;return {closed:false,focus(){},close(){},location:{set href(v){window.__popupUrl=v}}}}; document.getElementById("btnLogin").click()`); await sleep(800);
console.log("login popup:", await js(`JSON.stringify([window.__popup, window.__popupUrl])`)); await shot("alh-look-login-code.png");
await open({ signed_in: true, app_session: false, detail: { user: { display_name: "JoursBleu" } } }); await shot("alh-look-login-continue.png");
await open({ signed_in: true, app_session: true, detail: { user: { display_name: "JoursBleu" } } }); await sleep(1500); await shot("alh-look-chat-empty.png");

// 对话：/arena/sessions 返回追问，回答后返回方案；执行命令用假结果（不真的运行）
await js(`(()=>{const f=window.fetch;const J=(v)=>Promise.resolve(new Response(JSON.stringify(v),{status:200,headers:{"Content-Type":"application/json"}}));
 const q={session_id:"s",schema:"radeonrun.need_info/v1",state:"input-required",summary:"需要先确认两件事。",result:{schema:"radeonrun.need_info/v1",questions:["你希望用哪个模型？","这台机器给客户端用，还是只在本机用？"]}};
 const pl={session_id:"s",schema:"radeonrun.plan/v1",state:"input-required",steps:[{id:"s1",title:"确认 Ollama 已安装",run:"ollama --version",expect:"打印版本号"},{id:"s2",title:"拉取 qwen3:30b",run:"ollama pull qwen3:30b",expect:"下载完成"},{id:"s3",title:"在 Cherry Studio 里填入地址",expect:"能收到回复",run:""}],fixes:[],result:{schema:"radeonrun.plan/v1",title:"用 Ollama 运行 qwen3:30b",summary:"Windows 原生安装 Ollama，不用 Docker。",engine:"Ollama",model:"qwen3:30b",quantization:"Q4_K_M",method:"Windows 原生安装",notes:["gfx1151 在 Windows 上可能走 Vulkan 后端"],sources:[{url:"https://docs.ollama.com/gpu",note:"GPU 支持"}],endpoint:{base_url:"http://127.0.0.1:11434/v1",model:"qwen3:30b",api_key:"local"}}};
 let n=0; window.fetch=(u,o)=>{u=String(u);
  if(u.endsWith("/arena/sessions"))return J(q);
  if(u.endsWith("/answer"))return J(pl);
  if(u.includes("/steps/")&&u.endsWith("/run"))return J({ok:true,run:{output:"ollama version is 0.9.1"}});
  return f(u,o);};})()`);
await js(`document.querySelector("#viewApp .nav button[data-tab=chat]").click(); document.getElementById("input").value="在这台电脑上跑 qwen3:30b，给 Cherry Studio 用"; document.getElementById("send").click()`);
await sleep(600); await shot("alh-look-chat-questions.png");
await js(`document.getElementById("input").value="Ollama，本机用就行"; document.getElementById("send").click()`);
await sleep(600); await shot("alh-look-chat-plan.png");
await js(`document.querySelector("[data-plan-start]").click()`); await sleep(400);
await js(`document.querySelector(".modal .btn.primary").click()`); await sleep(1500); await shot("alh-look-chat-run.png");

for (const t of ["services", "cloud", "machine"]) { await js(`document.querySelector('[data-tab=${t}]').click()`); await sleep(t === "machine" ? 5000 : 1200); await shot(`alh-look-${t}.png`); }
await js(`document.querySelector('[data-tab=chat]').click()`); await sleep(600);
await js(`document.querySelector("#viewApp [data-theme-menu]").click()`); await sleep(400); await shot("alh-look-theme-menu.png");
for (const t of ["light", "aquatic", "desert", "dusk", "night"]) { await js(`document.querySelector("#viewApp [data-theme-menu]").click()`); await sleep(200); await js(`document.querySelector('[data-set-theme=${t}]').click()`); await sleep(400); await shot(`alh-look-theme-${t}.png`); }
await js(`applyTheme("dark")`);
ws.close(); p.kill(); process.exit(0);
