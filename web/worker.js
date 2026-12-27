// One helper of the page. It answers each message with the same `id`
import { open } from "./kinyras.js";
let k;
onmessage = async ({ data: m }) => {
  const r = { id: m.id, do: m.do };
  try {
    if (m.do === "open") k = await open(m.module);
    if (m.do === "load") Object.assign(r, k.load(m.text));
    if (m.do === "rows") {
      const t = performance.now();
      r.rows = k.rows(m.w, m.h, m.from, m.to, 1, m.time);
      r.took = performance.now() - t;
      Object.assign(r, { w: m.w, h: m.h, from: m.from, pass: m.pass, steps: k.steps() });
    }
    if (m.do === "check") { r.n = m.n; k.check(m.n); }
    if (m.do === "rust" || m.do === "slang") r.text = k[m.do](m.text);
  } catch (e) {
    Object.assign(r, { stopped: e.message, broken: !!e.broken });
  }
  r.memory = k?.memory();
  postMessage(r, r.rows ? [r.rows.buffer] : []);
};
