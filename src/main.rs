//! `kin check file.kin.. [-- name]`: runs checks. `kin run name file.kin.. [-- JSON ..]`: computes a value. `kin rust file.kin..`: exports Rust source.
use kinyras::{data, rt, run, rust_out};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match go(&args) {
        Ok(ok) => if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE },
        Err(e) => {
            println!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn go(args: &[String]) -> Result<bool, String> {
    let use_ = "kin check file.kin.. [-- part of a name]\nkin run name file.kin.. [-- JSON ..]\nkin rust file.kin.. [-- tests json]";
    let (cmd, rest) = args.split_first().ok_or(use_)?;
    let cut = rest.iter().position(|a| a == "--").unwrap_or(rest.len());
    let (files, more) = (&rest[..cut], rest.get(cut + 1..).unwrap_or(&[]));
    match cmd.as_str() {
        "check" => {
            let l = run::load(run::sources(files)?, &[])?;
            Ok(run::report(&l, more.first().map_or("", |x| x)))
        }
        "run" => {
            let (name, files) = files.split_first().ok_or(use_)?;
            let l = run::load(run::sources(files)?, &[])?;
            let k = *l.program.index.get(name).ok_or(format!("there is no value named `{name}`"))?;
            let given = more.iter().map(|a| serde_json::from_str(a).map_err(|e| format!("{a}: {e}"))).collect::<Result<Vec<_>, _>>()?;
            let t = l.program.funcs[k].ret.clone();
            println!("{}", l.call(k, given, move |p| unsafe { data::to_json(&t, rt::world(), p) })?);
            Ok(true)
        }
        "rust" => {
            let files = run::sources(files)?;
            print!("{}", rust_out::export(&run::parse(&files)?, more.iter().any(|x| x == "tests" || x == "\u{c2dc}\u{d5d8}"), more.iter().any(|x| x == "json")));
            Ok(true)
        }
        _ => Err(use_.into()),
    }
}
