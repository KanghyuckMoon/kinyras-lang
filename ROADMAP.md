# Roadmap

The aim is to write whole programs in Kinyras. For now they are written in Rust and only heavy computations move over.
The order below is the plan. There are no dates, and it will change as we learn.

At every stage a computation only moves if its results match the original to the bit and it is not slower where it is
used. If it is slower, the language is fixed first.

## Done
- Checks that run without a build: reading, types, machine code
- Computing again only what changed, with results kept between runs
- Export to Rust
- Two real computations moved over and compared with their Rust originals

## 1. Use exported Rust in a real product (in progress)
Keep the Kinyras source as the original and ship the Rust that `kin rust` writes. It should run about as fast as Rust
written by hand, and a test should fail if the two ever drift apart.

## 2. Move more computations, one at a time
- Start new computations in Kinyras
- Add what they turn out to need. Recursion and `match` are known gaps
- Lay out data and handle several items at once automatically, to close the speed gap with Rust

## 3. Shaders
Write a formula once and run it on both the CPU and the GPU, so the two cannot disagree.

## 4. The outside world
Files, windows and the graphics card, so that a program does not need a Rust host.

## 5. Release builds without Rust
Hand programs to LLVM directly for optimised builds, instead of going through exported Rust. Development keeps the
current path with no build step.

## 6. Kinyras in Kinyras
The compiler itself is written in Rust today. It moves last.
