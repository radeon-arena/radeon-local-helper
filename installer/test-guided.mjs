// 实测分步部署（真实调用 Radeon Arena A2A，需已登录）：推荐框架 → 选一个推荐以外的框架 → 推荐模型 → 选模型 → 方案。不执行任何命令。
// 用法：node installer/test-guided.mjs [框架选择] [模型选择] [--run]
// 加 --run：确认方案并在本机按顺序执行（会安装软件、下载模型），手动步骤跳过；某步失败时打印 A2A 的修复办法后停下；
// 全部成功后登记进“本地服务”、对地址发一次聊天请求，再把结果反馈给 A2A。
import { readFileSync } from "node:fs";
import { join } from "node:path";
const d = JSON.parse(readFileSync(join(process.env.LOCALAPPDATA, "AMDLocalLLMHelper", "daemon.json"), "utf8"));
const api = async (method, path, body) => {
  const r = await fetch(d.url + "/api/v1" + path, { method, headers: { Authorization: "Bearer " + d.token, "Content-Type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
  const j = await r.json(); if (!r.ok) throw new Error(JSON.stringify(j)); return j;
};
const show = (tag, r, t0) => {
  const x = r.result || {};
  console.log(`\n== ${tag}（${((Date.now() - t0) / 1000).toFixed(0)} 秒）schema=${r.schema} stage=${x.stage ?? ""} session=${r.session_id}`);
  if (x.accepted) console.log("accepted:", JSON.stringify(x.accepted));
  if (x.analysis) console.log("analysis:", x.analysis.slice(0, 400));
  if (x.question) console.log("question:", x.question);
  for (const o of x.options || []) console.log(` - ${o.name}${o.recommended ? " [推荐]" : ""}：${o.description}${o.reason ? " / " + o.reason : ""}`.slice(0, 220));
  if (r.schema === "radeonrun.plan/v1") { console.log("plan:", x.title, "|", x.engine, "|", x.model, "|", x.method); (r.steps || []).forEach((s, i) => console.log(`  ${i + 1}. ${s.title}${s.run ? " :: " + s.run.replace(/\s+/g, " ").slice(0, 140) : ""}`)); }
  if (r.schema === "radeonrun.need_info/v1") console.log("questions:", JSON.stringify(x.questions));
  if (r.schema === "radeonrun.error/v1") console.log("error:", JSON.stringify(x));
};
const RUN = process.argv.includes("--run");
const args = process.argv.slice(2).filter((x) => x !== "--run");
const fw = args[0] || "我想用 Ollama", model = args[1];
let t = Date.now(); const a = await api("POST", "/arena/guided", { need: "在这台电脑上部署一个本地大模型，给客户端用 OpenAI 兼容地址调用" }); show("框架推荐", a, t);
t = Date.now(); const b = await api("POST", `/arena/sessions/${a.session_id}/choose`, { stage: "framework", choice: fw }); show(`选框架：${fw}`, b, t);
if ((b.result || {}).stage !== "model") process.exit(0);
const pick = model || ((b.result.options || []).find((o) => o.recommended) || b.result.options[0]).name;
t = Date.now(); const c = await api("POST", `/arena/sessions/${a.session_id}/choose`, { stage: "model", choice: pick }); show(`选模型：${pick}`, c, t);
if (!RUN || c.schema !== "radeonrun.plan/v1") process.exit(0);
const sid = a.session_id;
const run = (id) => api("POST", `/arena/sessions/${sid}/steps/${encodeURIComponent(id)}/run`, { confirm: true });
for (const [i, s] of (c.steps || []).entries()) {
  if (!s.run) { console.log(`\n-- 第 ${i + 1} 步是手动步骤，跳过：${s.title}`); continue; }
  t = Date.now();
  let r = await run(s.id);
  // 失败时按界面的做法：执行 A2A 给的第一个修复，成功后重试这一步；重试仍失败但修复已成功，视为修复替代了这一步
  if (!r.ok && r.fix && !r.fix.error && (r.fix.fixes || []).length) {
    console.log(`\n-- 第 ${i + 1} 步失败，A2A 诊断：${(r.fix.result?.diagnosis || "").slice(0, 300)}`);
    let fixOk = true;
    for (const x of r.fix.fixes[0].steps || []) {
      if (!x.run) { console.log("   修复里有手动步骤，停下：", x.title); fixOk = false; break; }
      const fr = await run(x.id);
      console.log(`   修复 ${x.id} ${fr.ok ? "成功" : "失败"}：${x.title}`);
      if (fr.run?.output) console.log(fr.run.output.slice(-400));
      if (!fr.ok) { fixOk = false; r = fr; break; }
    }
    if (fixOk) {
      const again = await run(s.id);
      r = again.ok ? again : { ok: true, run: { output: "（重试仍失败，修复已完成这一步的工作，继续）" } };
    }
  }
  console.log(`\n-- 第 ${i + 1} 步 ${r.ok ? "成功" : "失败"}（${((Date.now() - t) / 1000).toFixed(0)} 秒）：${s.title}`);
  if (r.run?.output) console.log(r.run.output.slice(-800));
  if (!r.ok) {
    console.log("error:", (r.error || "").slice(-800));
    if (r.fix && !r.fix.error) { console.log("A2A 诊断:", r.fix.result?.diagnosis || r.fix.summary); for (const f of r.fix.fixes || []) { console.log(" 修复:", f.label); for (const x of f.steps || []) console.log("   ", x.id, "::", x.title, "::", (x.run || "手动").replace(/\s+/g, " ").slice(0, 200)); } }
    else console.log("fix:", JSON.stringify(r.fix).slice(0, 400));
    console.log("session:", sid); process.exit(2);
  }
}
const reg = await api("POST", `/arena/sessions/${sid}/register`, {});
console.log("\n登记本地服务:", JSON.stringify(reg));
const ep = c.result.endpoint || {};
let ok = false, note = "";
try {
  const r = await fetch(ep.base_url + "/chat/completions", { method: "POST", headers: { "Content-Type": "application/json", Authorization: "Bearer " + (ep.api_key || "x") },
    body: JSON.stringify({ model: ep.model, messages: [{ role: "user", content: "用一句话介绍你自己。" }], max_tokens: 64 }) });
  const j = await r.json(); ok = r.ok; note = ok ? "test-guided --run: chat ok" : `chat HTTP ${r.status}`;
  console.log("聊天:", r.status, JSON.stringify(j.choices?.[0]?.message || j).slice(0, 300));
} catch (e) { note = "chat failed: " + e.message; console.log(note); }
const fin = await api("POST", `/arena/sessions/${sid}/result`, { success: ok, note });
console.log("反馈:", fin.schema, (fin.summary || "").slice(0, 200));
