// Runs Kinyras in a page or a worker (and in Node, for the tests): `const k = await open(module)`.
// The compiler is WebAssembly itself. It hands the code it makes to `link` below, which joins it to the same memory.

/** `module`: a WebAssembly.Module of kinyras_web.wasm */
export async function open(module) {
  let x, top;
  const Left = class extends Error {};
  const bytes = (at, n) => new Uint8Array(x.memory.buffer, at >>> 0, n);
  const read = (at) => new TextDecoder().decode(bytes(at, x.kin_size()).slice());
  const words = () => new DataView(x.memory.buffer);
  const kin = {
    // places that the last program left are used again: a table that only grows takes the memory of the page, some of it at every change
    room: (n) => {
      const t = x.__indirect_function_table, at = top;
      top += n;
      if (top > t.length) t.grow(top - t.length);
      return at;
    },
    link: (at, n) => {
      const m = new WebAssembly.Module(bytes(at, n).slice());
      new WebAssembly.Instance(m, { e: { m: x.memory, t: x.__indirect_function_table, s: x.__stack_pointer } });
    },
    leave: () => { throw new Left("stop"); },
  };
  // the little that the standard library of Rust asks of a system
  let said = "";
  const wasi = {
    // 0 asks for the time since 1970, any other clock only counts on
    clock_time_get: (which, __, at) => { words().setBigUint64(at, BigInt(Math.round((which === 0 ? performance.timeOrigin + performance.now() : performance.now()) * 1e6)), true); return 0; },
    clock_res_get: (_, at) => { words().setBigUint64(at, 1000n, true); return 0; },
    random_get: (at, n) => { crypto.getRandomValues(bytes(at, n)); return 0; },
    environ_sizes_get: (a, b) => { words().setUint32(a, 0, true); words().setUint32(b, 0, true); return 0; },
    environ_get: () => 0,
    args_sizes_get: (a, b) => wasi.environ_sizes_get(a, b),
    args_get: () => 0,
    fd_write: (_, list, n, done) => {
      let all = 0;
      for (let i = 0; i < n; i++) {
        const at = words().getUint32(list + 8 * i, true), len = words().getUint32(list + 8 * i + 4, true);
        said = (said + new TextDecoder().decode(bytes(at, len).slice())).slice(-4000);
        all += len;
      }
      words().setUint32(done, all, true);
      return 0;
    },
    sched_yield: () => 0,
    // sleeping: the one thing asked for is a clock, and a page can only wait by counting
    poll_oneoff: (asked, told, _, n) => {
      const w = words();
      const until = performance.now() + Number(w.getBigUint64(asked + 24, true)) / 1e6;
      while (performance.now() < until);
      w.setBigUint64(told, w.getBigUint64(asked, true), true);
      w.setBigUint64(told + 8, 0n, true);
      w.setUint32(n, 1, true);
      return 0;
    },
    proc_exit: (n) => { throw new Error("left with " + n); },
  };
  // there are no files here: 8 is "no such descriptor"
  const none = new Proxy(wasi, { get: (o, k) => o[k] ?? (() => 8) });
  const imports = { kin, wasi_snapshot_preview1: {} };
  for (const i of WebAssembly.Module.imports(module)) if (i.module !== "kin") imports[i.module][i.name] = none[i.name];
  x = (await WebAssembly.instantiate(module, imports)).exports;
  x._initialize?.();
  const stack = x.__stack_pointer.value;
  const table = x.__indirect_function_table;
  const from = top = table.length;
  /** Lets go of the code of the last program */
  const forget = () => { while (top > from) table.set(--top, null); };

  const put = (text) => {
    const b = new TextEncoder().encode(text);
    const at = x.kin_room(b.length);
    bytes(at, b.length).set(b);
  };
  /** Runs `f`. A program that stops gives its message as an error with `stopped` */
  const guard = (f) => {
    try { return f(); } catch (e) {
      x.__stack_pointer.value = stack;
      if (e instanceof Left) throw Object.assign(new Error(read(x.kin_why())), { stopped: true });
      if (e instanceof RangeError) throw Object.assign(new Error("the program calls itself too deep, or needs too much memory"), { stopped: true, broken: true });
      const why = /memory allocation|out of memory/i.test(said + e) ? "the program needs more memory than a page can give" : said.trim() || String(e);
      throw Object.assign(new Error(why), { broken: true });
    }
  };
  return {
    /** `{ bad }`, or `{ draws, moves, checks }` */
    load: (text) => guard(() => (forget(), put(text), JSON.parse(read(x.kin_load())))),
    /** Colours of the rows `from, from + by, ..` below `to` */
    rows: (w, h, from, to, by, time) => guard(() => { const at = x.kin_rows(w, h, from, to, by, time); return bytes(at, x.kin_size()).slice(); }),
    check: (n) => guard(() => x.kin_check(n)),
    steps: () => JSON.parse(read(x.kin_steps())),
    rust: (text) => guard(() => (put(text), read(x.kin_rust()))),
    slang: (text) => guard(() => (put(text), read(x.kin_slang()))),
    /** The text as a shader (GLSL ES 3.00): `{ bad }`, or `{ text, given: [[name, name in the shader, type]] }`. The numbers of `names` may change without a new one */
    glsl: (text, names) => guard(() => (put(names.join(" ") + "\n" + text), JSON.parse(read(x.kin_glsl())))),
    /** The memory of a value of the loaded program without parameters, in words. Before a list stands its length */
    value: (name) => guard(() => { put(name); const at = x.kin_value(); return new Uint32Array(bytes(at, x.kin_size()).slice().buffer); }),
    /** How long the table of functions is */
    places: () => table.length,
    memory: () => x.memory.buffer.byteLength,
  };
}
