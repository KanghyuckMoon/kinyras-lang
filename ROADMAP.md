# Roadmap

The aim is to write whole programs in Kinyras. For now they are written in Rust and only heavy computations move over.
The order below is the plan. There are no dates, and it will change as we learn.

At every stage a computation only moves if its results match the original to the bit and it is not slower where it is
used. If it is slower, the language is fixed first.

## Done
- Checks that run without a build: reading, types, machine code
- Computing again only what changed, with results kept between runs
- Export to Rust
- Export to Rust that people can keep and edit (`plain`)
- Real computations moved over and compared with their Rust originals
- Changing formulas inside a running Rust program (`kin rust .. -- live=names`)
- The same for heavy computations with lists, at full speed (`plug=names`)
- `for par` on all cores without a build
- Choices (enums) and `match`, with a check that no value is forgotten
- Lists of a fixed length and narrow integers that wrap around (`[f32; 4]`, `u8` to `u32`, `i32`)
- A converter from Rust (`from-rust`) that compares the answers of both and marks what could be computed in a better way
- Reading and writing JSON and TOML (`as data`), and values that can fail (`T!`, `Result<T, E>` and `?`)
- Strings that are built, taken apart and read (`format!`, `split`, `parse`), and maps and sets in the order of their keys
- JSON without a fixed shape (`Json`), shapes and answers that borrow (`&T`) without lifetimes to write, and types of the Rust
  around it (`as rust`)
- Files and the clock, in `act`s that are kept apart from values
- Methods and traits (`impl`, `trait`), also ones that the Rust around it already has; different computations at the same time
  (`par(a, b)`), and one value for many holders (`Arc`)

## 1. Use exported Rust in a real product (in progress)
Keep the Kinyras source as the original and ship the Rust that `kin rust` writes. It should run about as fast as Rust
written by hand, and a test should fail if the two ever drift apart.

## 2. Move more computations, one at a time
- Start new computations in Kinyras
- Add what they turn out to need. What blocks the most of our own Rust now, in order: `Box`, `Rc` and
  `Cell`, printing, closures that are kept, generics
- Lay out data and handle several items at once automatically, to close the speed gap with Rust

## 3. Shaders
Write a formula once and run it on both the CPU and the GPU, so the two cannot disagree. Formulas already go to Slang
(`kin slang`). Next: whole passes, with their buffers, textures and rays.

## 4. The outside world
The network, windows and the graphics card, so that a program does not need a Rust host.

## 5. Release builds without Rust
Hand programs to LLVM directly for optimised builds, instead of going through exported Rust. Development keeps the
current path with no build step.

## 6. Kinyras in Kinyras
The compiler itself is written in Rust today. It moves last.
