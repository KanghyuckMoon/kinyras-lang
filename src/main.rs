//! `kin check file.kin.. [-- name]`: runs checks. `kin run name file.kin.. [-- JSON ..]`: computes a value. `kin slow file.kin..`: tells where the time goes. `kin rust file.kin..`: exports Rust source.
//! `kin slang file.kin.. -- names prefix`: exports values for a shader.
//! `kin plug file.kin.. -- names library`: compiles changed values for a running Rust program.
use kinyras::{data, plug, rt, run, rust_out, slang_out, slow};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match go(&args) {
        Ok(ok) => if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE },
        Err(e) => {
            // what `rust` and `slang` print is often sent to a file
            if matches!(args.first().map(String::as_str), Some("rust" | "slang")) { eprintln!("{e}") } else { println!("{e}") }
            ExitCode::FAILURE
        }
    }
}

fn go(args: &[String]) -> Result<bool, String> {
    let use_ = "kin check file.kin.. [-- part of a name]\nkin run name file.kin.. [-- JSON ..]\nkin slow file.kin.. [-- part of a check's name, or a value and its arguments: JSON or @file]\nkin rust file.kin.. [-- tests json plain]\nkin rust file.kin.. -- live=name,name | plug=name,name\nkin plug file.kin.. -- name,name library\nkin slang file.kin.. -- name,name [prefix]";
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
        "slow" => {
            let given = more.iter().skip(1).map(|a| {
                let text = a.strip_prefix('@').map_or(Ok(a.clone()), |f| std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}")))?;
                serde_json::from_str(&text).map_err(|e| format!("{a}: {e}"))
            }).collect::<Result<Vec<_>, _>>()?;
            print!("{}", slow::find(files, &[], more.first().map_or("", |x| x), given)?);
            Ok(true)
        }
        "rust" => {
            let files = run::sources(files)?;
            if let Some(names) = more.iter().find_map(|x| x.strip_prefix("live=")) {
                print!("{}", rust_out::export_live(&run::parse(&files)?, &names.split(',').collect::<Vec<_>>())?);
                return Ok(true);
            }
            if let Some(names) = more.iter().find_map(|x| x.strip_prefix("plug=")) {
                print!("{}", rust_out::export_plug(&run::parse(&files)?, &names.split(',').collect::<Vec<_>>())?);
                return Ok(true);
            }
            let (tests, json) = (more.iter().any(|x| x == "tests" || x == "\u{c2dc}\u{d5d8}"), more.iter().any(|x| x == "json"));
            if more.iter().any(|x| x == "plain") {
                print!("{}", rust_out::export_plain(&files, tests, json)?);
                return Ok(true);
            }
            print!("{}", rust_out::export(&run::parse(&files)?, tests, json));
            Ok(true)
        }
        "slang" => {
            let names = more.first().ok_or(use_)?;
            print!("{}", slang_out::export(&run::parse(&run::sources(files)?)?, &names.split(',').collect::<Vec<_>>(), more.get(1).map_or("", |x| x))?);
            Ok(true)
        }
        "plug" => {
            let [names, out] = more else { return Err(use_.into()) };
            plug::build(&run::sources(files)?, &names.split(',').collect::<Vec<_>>(), std::path::Path::new(out))?;
            Ok(true)
        }
        _ => Err(use_.into()),
    }
}
