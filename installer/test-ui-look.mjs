// 只看界面外观：在页面里用假数据替换登录和接口返回，截各页面（不需要真的登录、不部署、不调用在线模型）。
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
await open({ signed_in: true, app_session: true, detail: { user: { display_name: "JoursBleu" } } }); await sleep(2500); await shot("alh-look-deploy.png");
await js(`(()=>{document.getElementById("job").classList.remove("hidden");steps=[{title:"准备 Lemonade",state:"done"},{title:"下载模型",state:"done"},{title:"启动服务",state:"run"}];renderSteps();document.getElementById("jobStep").textContent="正在部署";
 showResult({status:"succeeded",result:{deployment:{base_url:"http://127.0.0.1:13405/v1",served_model:"Qwen3.5-0.8B-GGUF"},verify:{reply:"你好，我是 Qwen。",tokens_per_second:74.5}}});})()`);
await sleep(500); await shot("alh-look-deploy-done.png");
for (const t of ["services", "assistant", "cloud", "machine"]) { await js(`document.querySelector('[data-tab=${t}]').click()`); await sleep(t === "machine" ? 5000 : 1200); await shot(`alh-look-${t}.png`); }
await js(`document.querySelector('[data-tab=deploy]').click()`); await sleep(600);
await js(`document.querySelector("#viewApp [data-theme-menu]").click()`); await sleep(400); await shot("alh-look-theme-menu.png");
for (const t of ["light", "aquatic", "desert", "dusk", "night"]) { await js(`document.querySelector('[data-set-theme=${t}]') || document.querySelector("#viewApp [data-theme-menu]").click()`); await sleep(200); await js(`document.querySelector('[data-set-theme=${t}]').click()`); await sleep(400); await shot(`alh-look-theme-${t}.png`); }
await js(`applyTheme("dark")`);
ws.close(); p.kill(); process.exit(0);
