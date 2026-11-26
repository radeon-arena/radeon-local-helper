// 实测分步部署（真实调用 Radeon Arena A2A，需已登录）：推荐框架 → 选一个推荐以外的框架 → 推荐模型 → 选模型 → 方案。不执行任何命令。
// 用法：node installer/test-guided.mjs [框架选择] [模型选择]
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
const fw = process.argv[2] || "我想用 Ollama", model = process.argv[3];
let t = Date.now(); const a = await api("POST", "/arena/guided"); show("框架推荐", a, t);
t = Date.now(); const b = await api("POST", `/arena/sessions/${a.session_id}/choose`, { stage: "framework", choice: fw }); show(`选框架：${fw}`, b, t);
if ((b.result || {}).stage !== "model") process.exit(0);
const pick = model || ((b.result.options || []).find((o) => o.recommended) || b.result.options[0]).name;
t = Date.now(); const c = await api("POST", `/arena/sessions/${a.session_id}/choose`, { stage: "model", choice: pick }); show(`选模型：${pick}`, c, t);
