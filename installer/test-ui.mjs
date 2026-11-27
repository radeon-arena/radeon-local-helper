// 用 Edge 无头模式 + CDP 走一遍图形界面：部署 → 我的服务 → 在线模型 → 本机，各截一张图。
// 用法：node installer/test-ui.mjs（需本地服务在运行；会真实部署方案里的推荐模型）
import { spawn } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
const d = JSON.parse(readFileSync(join(process.env.LOCALAPPDATA, "RadeonLocalHelper", "daemon.json"), "utf8"));
const edge = join(process.env["ProgramFiles(x86)"], "Microsoft", "Edge", "Application", "msedge.exe");
const out = process.env.TEMP;
const p = spawn(edge, ["--headless=new", "--disable-gpu", "--remote-debugging-port=9333", `--user-data-dir=${join(out, "rlh-edge-cdp")}`, "--window-size=1280,800", "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws;
for (let i = 0; i < 40 && !ws; i++) {
  await sleep(250);
  try { const t = await (await fetch("http://127.0.0.1:9333/json")).json(); const pg = t.find((x) => x.type === "page"); if (pg) ws = new WebSocket(pg.webSocketDebuggerUrl); } catch {}
}
await new Promise((r) => ws.addEventListener("open", r));
let id = 0; const pend = new Map();
ws.addEventListener("message", (m) => { const x = JSON.parse(m.data); if (x.id && pend.has(x.id)) { pend.get(x.id)(x); pend.delete(x.id); } });
const cdp = (method, params = {}) => new Promise((r) => { const i = ++id; pend.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const js = async (expr) => (await cdp("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true })).result?.result?.value;
const shot = async (name) => { const r = await cdp("Page.captureScreenshot", { format: "png" }); writeFileSync(join(out, name), Buffer.from(r.result.data, "base64")); console.log("shot", name); };
await cdp("Page.enable"); await cdp("Runtime.enable");
await cdp("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
await cdp("Page.navigate", { url: "about:blank" }); await sleep(300); // 同一地址只改片段不会重新加载，先离开
await cdp("Page.navigate", { url: `${d.url}/ui#token=${d.token}` });
await sleep(3000);
// 图形界面首次打开先显示登录页；本机已有账号时点“以这个账号继续”（测试结束删掉确认标记，恢复首次打开的状态）
await shot("rlh-ui-login-real.png");
if (await js(`!document.getElementById("viewLogin").classList.contains("hidden")`)) { await js(`document.getElementById("btnContinue").click()`); await sleep(2500); }
console.log("who:", await js(`document.getElementById("who").textContent`), "|", await js(`document.title`), await js(`!!document.getElementById("jobSteps")`));
await js(`document.getElementById("btnDeploy").click()`);
for (let i = 0; i < 600; i++) {
  await sleep(1000);
  const s = await js(`document.getElementById("jobStep").textContent`);
  if (/部署完成|部署失败/.test(s)) { console.log("deploy:", s, "|", await js(`document.getElementById("jobResult").innerText.slice(0,300)`)); break; }
  if (i % 15 === 0) console.log("…", s, await js(`document.getElementById("jobProg").textContent`));
}
await shot("rlh-ui-deploy.png");
await js(`document.querySelector('[data-tab=services]').click()`); await sleep(2500);
console.log("services:", await js(`document.getElementById("svcRows").innerText`)); await shot("rlh-ui-services.png");
await js(`document.querySelector('[data-tab=cloud]').click()`); await sleep(3000);
await js(`document.getElementById("cloudQ").value="用一句话介绍 Radeon 8060S"; document.getElementById("btnAsk").click()`);
for (let i = 0; i < 120; i++) { await sleep(1000); const a = await js(`[...document.querySelectorAll("#cloudThread .msg-a")].pop()?.textContent || ""`); if (a) { console.log("cloud:", a.slice(0, 120)); break; } }
await shot("rlh-ui-cloud.png");
await js(`document.querySelector('[data-tab=machine]').click()`); await sleep(5000);
console.log("hw:", (await js(`document.getElementById("hw").innerText`)).replace(/\s+/g, " ").slice(0, 200)); await shot("rlh-ui-machine.png");
await js(`document.querySelector('[data-tab=assistant]').click()`); await sleep(800); await shot("rlh-ui-assistant.png");
// 登录页：只在页面里把 /login 的返回改成“未登录”和一个假确认码，不真的退出、不发起授权
await cdp("Page.addScriptToEvaluateOnNewDocument", { source: `{const f=window.fetch;window.open=()=>null;window.fetch=(u,o)=>String(u).endsWith("/api/v1/login")?Promise.resolve(new Response(JSON.stringify((o&&o.method)==="POST"?{user_code:"ABCD-1234",verification_uri:"https://github.com/login/device",expires_in:5}:{signed_in:true,app_session:false,detail:{user:{display_name:"JoursBleu"}}}),{status:200,headers:{"Content-Type":"application/json"}})):f(u,o);}` });
await cdp("Page.navigate", { url: "about:blank" }); await sleep(300); // 同一地址只改片段不会重新加载，先离开
await cdp("Page.navigate", { url: `${d.url}/ui#token=${d.token}` }); await sleep(2000); await shot("rlh-ui-login.png");
await js(`document.getElementById("btnLogin").click()`); await sleep(800); await shot("rlh-ui-login-code.png");
ws.close(); p.kill();
try { (await import("node:fs")).unlinkSync(join(process.env.LOCALAPPDATA, "RadeonLocalHelper", "app-session")); } catch {}
process.exit(0);
