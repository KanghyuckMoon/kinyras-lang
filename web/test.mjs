// node web/test.mjs [kinyras_web.wasm]: the checks of tests/ok and of the examples, in WebAssembly
import { open } from "./kinyras.js";
import { readFileSync, readdirSync } from "node:fs";
const at = (p) => new URL(p, import.meta.url);
const module = new WebAssembly.Module(readFileSync(process.argv[2] ?? at("target/wasm32-wasip1/release/kinyras_web.wasm")));
const list = (d) => readdirSync(at(d)).filter((f) => f.endsWith(".kin")).map((f) => [f, readFileSync(at(d + f), "utf8")]);
let [good, wrong] = [0, 0];
const say = (ok, what) => { ok ? good++ : (wrong++, console.log("WRONG", what)); };
const stops = (f) => { try { f(); return ""; } catch (e) { return e.stopped ? e.message : "broken: " + e.message; } };

for (const [name, text] of [...list("../tests/ok/"), ...list("examples/")]) {
  const k = await open(module);
  const l = k.load(text);
  if (l.bad) { say(false, `${name}: ${l.bad}`); continue; }
  l.checks.forEach((c, i) => {
    const e = stops(() => k.check(i));
    // a page has no files: these two stop with a reason, and the page goes on
    const files = ["a_file_is_written_and_read", "why_a_file_cannot_be_used"].includes(c);
    say(files ? e && !e.startsWith("broken") : !e, `${name} ${c}: ${e}`);
  });
  if (l.draws) say(k.rows(64, 36, 0, 36, 1, 0.5).length === 64 * 36 * 4, `${name}: its picture`);
  if (l.draws) say(k.rust(text).includes("fn pixel"), `${name}: its Rust`);
  if (l.draws) {
    const g = k.glsl(text, []);
    say(g.text?.includes("vec3 k_pixel(float"), `${name}: its shader ${g.bad}`);
    // what the shader reads: a list has its length in front
    for (const [n, , t] of g.given ?? []) say(k.value(n).length >= (t === "list" ? 1 + k.value(n)[0] : 1), `${name}: ${n}`);
  }
}

// mistakes, and that the next run works after them
const k = await open(module);
const l = k.load(`value first(a: [int], i: int) -> int { a[i] }
check good { must first([1, 2], 1) == 2; }
check outside { must first([1, 2], 5) == 2; }
check differs { must first([1, 2], 0) == 2; }`);
say(!l.bad, l.bad);
say(stops(() => k.check(0)) === "", "a check that holds");
say(/your code:1/.test(stops(() => k.check(1))), "a list read past its end: " + stops(() => k.check(1)));
say(/differs|must/.test(stops(() => k.check(2))), "a `must` that does not hold: " + stops(() => k.check(2)));
say(stops(() => k.check(0)) === "", "a check after one that stopped");
say(/unknown name `q`/.test(k.load("value a -> int { q }").bad), "an unknown name");
// room in the table is used again, however often a program changes
{
  const before = k.places();
  for (let i = 0; i < 20; i++) k.load(`value first(a: [int], i: int) -> int { a[i] + ${i} } check good { must first([1, 2], 1) == ${2 + i}; }`);
  const once = k.places();
  k.load(`value first(a: [int], i: int) -> int { a[i] + 77 } check good { must first([1, 2], 1) == 79; }`);
  say(once === k.places() && once <= before + 50 && stops(() => k.check(0)) === "", "places of the table: " + [before, once, k.places()]);
}
say(/has to be/.test(k.load("value pixel(x: int) -> int { x }").bad), "a `pixel` of another shape");
console.log(`${good} good, ${wrong} wrong`);
process.exit(wrong ? 1 : 0);
