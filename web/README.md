# Kinyras in a web page

`web/build.sh` makes the whole compiler into one WebAssembly file of about 4 MB. In a page it reads Kinyras, and where the command line would make machine code it makes more WebAssembly, which joins the same memory and runs at once. What did not change is not computed again, as everywhere else.

```js
import { open } from "./kinyras.js";
const kin = await open(await WebAssembly.compileStreaming(fetch("kinyras_web.wasm")));
const program = kin.load(text); // { bad: "the message" } or { draws, moves, checks: ["names"] }
kin.check(0);                   // throws an error with the message if the check does not hold
kin.rows(960, 540, 0, 540, 1, 0); // colours, 4 bytes for each point
kin.rust(text); kin.slang(text);  // the same text exported
kin.glsl(text, ["SIZE"]);         // { text, given } or { bad }: `pixel` as a shader for WebGL 2
kin.value("land");                // the memory of one of the values that shader wants, in words
```

- A picture comes from a value `pixel(x: f32, y: f32) -> v3`. The middle is `0, 0`, up is more `y`, and the picture is 1 high. With a third parameter `time: f32` it moves. The files in `examples` are written this way.
- `worker.js` does the same inside a web worker. Use workers: a program that never ends can only be stopped by ending its worker. Several of them can share a picture by rows.
- An error with `broken: true` means that this copy has to be thrown away (no memory left).
- `glsl` gives a shader without `main`: add one that calls `k_pixel`. `given` lists the values to hand in, `[name, name in the shader, type]`: those named in the call, whose numbers can then change without a new shader, and those that are computed once. A list is a texture of the kind `R32UI`, 2048 wide, filled with the words of `value`.
- One copy runs on one core, so `for par` takes turns. There are no files (an `act` that asks for one gets an `Err`) and no values from outside. The clock works.
- `../src/wasm.rs` is the part that writes WebAssembly.

`node web/test.mjs` runs the checks of `tests/ok` and `web/examples` this way.
