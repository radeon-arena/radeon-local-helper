// 在真实的 Edge 应用窗口（非无头）里检查 GitHub 登录弹窗的实际大小；只打开空白弹窗，不发起登录。
// 用法：node installer/test-login-popup.mjs（需本地服务在运行，会短暂出现两个窗口）
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
const d = JSON.parse(readFileSync(join(process.env.LOCALAPPDATA, "RadeonLocalHelper", "daemon.json"), "utf8"));
const edge = join(process.env["ProgramFiles(x86)"], "Microsoft", "Edge", "Application", "msedge.exe");
const p = spawn(edge, [`--app=${d.url}/ui#token=${d.token}`, "--remote-debugging-port=9335", `--user-data-dir=${join(process.env.TEMP, "rlh-edge-popup")}`, "--window-size=1280,800", "--window-position=200,100", "--no-first-run"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws;
for (let i = 0; i < 60 && !ws; i++) { await sleep(250); try { const t = await (await fetch("http://127.0.0.1:9335/json")).json(); const pg = t.find((x) => x.type === "page" && x.url.includes("/ui")); if (pg) ws = new WebSocket(pg.webSocketDebuggerUrl); } catch {} }
await new Promise((r) => ws.addEventListener("open", r));
let id = 0; const pend = new Map();
ws.addEventListener("message", (m) => { const x = JSON.parse(m.data); if (x.id && pend.has(x.id)) { pend.get(x.id)(x); pend.delete(x.id); } });
const cdp = (method, params = {}) => new Promise((r) => { const i = ++id; pend.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
await sleep(2500);
const r = await cdp("Runtime.evaluate", { expression: `(()=>{const w=openLoginWindow("");return new Promise(ok=>setTimeout(()=>{ok(JSON.stringify({main:[outerWidth,outerHeight],popup:w?[w.outerWidth,w.outerHeight,w.screenX,w.screenY]:null}));try{w.close()}catch(e){}},800))})()`, awaitPromise: true, userGesture: true, returnByValue: true });
console.log(r.result?.result?.value ?? JSON.stringify(r));
ws.close(); p.kill(); process.exit(0);
