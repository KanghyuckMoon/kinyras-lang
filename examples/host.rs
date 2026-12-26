//! Calling Kinyras from a Rust program, and giving it a value that Rust computes.
//! Run it with: cargo run --release --example host
use kinyras::{data, rt, run};
use std::sync::Arc;

const TEXT: &str = "
value height(x: f32) -> f32 { }
way height.host outside;

value area(from: f32, to: f32, n: int) -> f32 {
    let w = (to - from) / f32(n);
    sum(for i in 0..n { height(from + (f32(i) + 0.5) * w) * w })
}
";

fn main() -> Result<(), String> {
    // `sources` adds the values that are always available. Real programs pass file names here.
    let mut files = run::sources(&[])?;
    files.push(run::Source { name: "area.kin".into(), text: TEXT.into() });

    // An outside value gets the places of its arguments and of its result.
    // Its answer must depend on the arguments only, because it can be reused on the next run.
    let height: rt::Outside = Arc::new(|_, args, out| {
        let x = unsafe { args[0].cast::<f32>().read_unaligned() };
        unsafe { out.cast::<f32>().write_unaligned(x * x) };
        Ok(())
    });
    let loaded = run::load(files, &[("height", height)])?;

    let k = loaded.program.index["area"];
    let ret = loaded.program.funcs[k].ret.clone();
    let area = loaded.call(k, vec![0.0.into(), 3.0.into(), 1000.into()], move |p| unsafe { data::to_json(&ret, rt::world(), p) })?;
    println!("area under x*x from 0 to 3 = {area} (exactly 9)");
    Ok(())
}
