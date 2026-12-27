//! Rust to Kinyras. See README.md.
mod data;
mod files;
mod iter;
mod macros;
mod marks;
mod method;
mod program;
mod shadow;
#[cfg(test)]
mod tests;
mod translate;
mod types;
mod words;
mod world;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use world::Id;

const HOW: &str = "\
kin-from-rust write <root> <out> <dir>...      write all.kin, left.tsv, blocks.tsv and marks.tsv into <out>
kin-from-rust compare <root> <copy> <dir>...   turn <copy>, a plain copy of <root>, into one whose tests compare the answers
kin-from-rust report <copy> <logs>             what the tests of the copy found: compared.tsv in <logs>, and the totals
kin-from-rust show <root> <places> <dir>...     the Kinyras of single items, also of refused ones; places as in left.tsv, with commas
kin-from-rust known <root> <file> <case> <dir>...   which causes of `case` in a list made by hand the marks find. Its columns:
                                               case, file, functions, kinds, what it was
<dir> is a folder of crates within <root>, such as `src` or `crates`";

/// Lines that are neither blank nor a comment
fn code(w: &world::World, id: Id) -> usize {
    let i = &w.items[id];
    // its lines are those of its functions
    if matches!(i.what, world::What::Impl { .. }) {
        return 0;
    }
    w.files[i.file].text.lines().skip(i.lines.0 - 1).take(i.lines.1 - i.lines.0 + 1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).count()
}

/// The item that could not be moved itself, for one that only uses it
fn cause(ts: &types::Types, p: &program::Program, id: Id) -> Id {
    let mut at = id;
    for _ in 0..40 {
        if !p.done[at].gaps.is_empty() || p.out.get(&at).is_some_and(|s| !s.starts_with("uses ")) {
            break;
        }
        let Some(next) = p.done[at].uses.iter().find(|u| !p.kept.contains(u) && ts.vec_like(**u).is_none()) else { break };
        at = *next;
    }
    at
}

/// What stands in the way of an item: `language` where Kinyras lacks something, `converter` where this program does, `checker`
/// where the text was written and refused
fn reasons(p: &program::Program, id: Id) -> BTreeSet<String> {
    let plain = |s: &str| s.split('`').step_by(2).collect::<String>().replace(['\n', '\t'], " ");
    let gaps = &p.done[id].gaps;
    if gaps.is_empty() {
        return p.out.get(&id).map(|s| format!("checker: {}", plain(s))).into_iter().collect();
    }
    // a type that is not known mostly comes from what stands in the way elsewhere in the item
    let first: Vec<_> = gaps.iter().filter(|g| !g.what.contains("type is not known")).collect();
    let v = if first.is_empty() { gaps.iter().collect() } else { first };
    v.iter().map(|g| format!("{}: {}", if g.language { "language" } else { "converter" }, plain(&g.what))).collect()
}

fn write(w: &world::World, dir: &Path, out: &Path) {
    let ts = types::Types::new(w);
    let p = program::Program::make(&ts, true);
    std::fs::create_dir_all(out).unwrap();
    let (mut kin, mut left) = (String::new(), String::from("place\tname\tlines\treasons\tfound at\n"));
    let mut blocks: BTreeMap<String, (usize, usize, String)> = BTreeMap::new();
    let (mut moved, mut all) = (0, 0);
    for id in 0..w.items.len() {
        let n = code(w, id);
        all += n;
        if p.kept.contains(&id) {
            moved += n;
            let _ = write!(kin, "// {}\n{}\n", w.place(dir, id), p.text(id));
            continue;
        }
        if n == 0 {
            continue;
        }
        let at = cause(&ts, &p, id);
        let r = reasons(&p, at);
        let _ = writeln!(left, "{}\t{}\t{n}\t{}\t{} {}", w.place(dir, id), w.items[id].name, r.iter().cloned().collect::<Vec<_>>().join(" | "), w.place(dir, at), p.done[at].gaps.iter().map(|g| g.line.to_string()).collect::<Vec<_>>().join(" "));
        for k in &r {
            let b = blocks.entry(k.clone()).or_insert_with(|| (0, 0, w.place(dir, id)));
            b.0 += n;
            b.1 += if r.len() == 1 { n } else { 0 };
        }
    }
    let mut v: Vec<_> = blocks.into_iter().collect();
    v.sort_by_key(|b| std::cmp::Reverse(b.1.0));
    let mut t = String::from("lines it is in the way of\tlines with nothing else in the way\twhat\tfor example\n");
    v.iter().for_each(|(k, b)| _ = writeln!(t, "{}\t{}\t{k}\t{}", b.0, b.1, b.2));
    let found = marks::find(w);
    std::fs::write(out.join("all.kin"), kin).unwrap();
    std::fs::write(out.join("left.tsv"), left).unwrap();
    std::fs::write(out.join("blocks.tsv"), t).unwrap();
    std::fs::write(out.join("marks.tsv"), table(w, dir, &found)).unwrap();
    println!("{} of {} items, {moved} of {all} lines of code. {} marks. The answers are not compared yet: `compare`", p.kept.len(), w.items.len(), found.len());
}

fn table(w: &world::World, root: &Path, found: &[marks::Mark]) -> String {
    let mut o = String::from("loops around it\tplace\tin\tkind\tmark\n");
    for m in found {
        let i = &w.items[m.id];
        let file = &w.files[i.file].path;
        let _ = writeln!(o, "{}\t{}:{}\t{}\t{}\t{}", m.deep, file.strip_prefix(root).unwrap_or(file).display(), m.line, i.name, m.kind, m.say);
    }
    o
}

/// `kin-skip.txt` in the copy names places that rustc refuses when they are wrapped, one a line
fn compare(w: &world::World, root: &Path, copy: &Path) {
    let ts = types::Types::new(w);
    let p = program::Program::make(&ts, true);
    let skip: BTreeSet<String> = std::fs::read_to_string(copy.join("kin-skip.txt")).unwrap_or_default().lines().map(String::from).collect();
    let skip = (0..w.items.len()).filter(|i| skip.contains(&w.place(root, *i))).collect();
    let on = shadow::write(&ts, &p, root, copy, &skip);
    let mut o = String::new();
    for i in &p.kept {
        let kind = match &w.items[*i].what {
            world::What::Fn(_) | world::What::Method { .. } => "function",
            world::What::Const { .. } => "constant",
            _ => "shape",
        };
        let uses: Vec<String> = p.done[*i].uses.iter().map(|u| u.to_string()).collect();
        let _ = writeln!(o, "{i}\t{}\t{}\t{kind}\t{}\t{}\t{}", w.place(root, *i), w.items[*i].name, code(w, *i), on.contains(i), uses.join(","));
    }
    std::fs::write(copy.join("kin-ids.tsv"), o).unwrap();
    println!("{} of {} converted items compare themselves. Run the tests of the copy with KIN_COMPARE_LOG=<file>", on.len(), p.kept.len());
}

/// The verdicts of all logs. An item that ran without a comparison of its own counts when everything that ran through it agreed
fn report(copy: &Path, logs: &Path) {
    let ids = std::fs::read_to_string(copy.join("kin-ids.tsv")).expect("kin-ids.tsv, written by `compare`");
    let mut good: HashMap<usize, u64> = HashMap::new();
    let mut bad: HashMap<usize, String> = HashMap::new();
    let mut through: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    let mut called = BTreeSet::new();
    for f in std::fs::read_dir(logs).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "log")) {
        for l in String::from_utf8_lossy(&std::fs::read(f).unwrap()).lines() {
            let v: Vec<&str> = l.splitn(3, '\t').collect();
            let Some(id) = v.get(1).and_then(|v| v.parse::<usize>().ok()) else { continue };
            match v[0] {
                "called" => _ = called.insert(id),
                "good" => *good.entry(id).or_default() += v.get(2).and_then(|n| n.parse().ok()).unwrap_or(1),
                "bad" => _ = bad.entry(id).or_insert_with(|| v.get(2).unwrap_or(&"").replace('\t', " | ")),
                "through" => _ = through.entry(id).or_default().extend(v.get(2).and_then(|n| n.parse::<usize>().ok())),
                _ => {}
            }
        }
    }
    let rows: Vec<Vec<&str>> = ids.lines().map(|l| l.split('\t').collect()).collect();
    let verdict = |id: usize| {
        if bad.contains_key(&id) {
            "differs"
        } else if good.contains_key(&id) {
            "same"
        } else if through.get(&id).is_some_and(|t| t.iter().any(|i| good.contains_key(i) && !bad.contains_key(i))) {
            "same through another"
        } else if called.contains(&id) {
            "called, not compared"
        } else {
            "never ran"
        }
    };
    let functions: HashMap<usize, &str> = rows.iter().filter(|r| r[3] != "shape").map(|r| (r[0].parse().unwrap(), verdict(r[0].parse().unwrap()))).collect();
    // a shape is right when something that uses it agreed
    let mut held: HashMap<usize, bool> = HashMap::new();
    for _ in 0..6 {
        for r in &rows {
            let id: usize = r[0].parse().unwrap();
            let ok = if r[3] == "shape" { held.get(&id) == Some(&true) } else { functions[&id].starts_with("same") };
            r[6].split(',').filter_map(|u| u.parse::<usize>().ok()).filter(|_| ok).for_each(|u| _ = held.insert(u, true));
        }
    }
    let mut o = String::from("place\tname\tkind\tlines\tverdict\ttimes\twhy\n");
    let mut sum: BTreeMap<(&str, &str), (usize, usize)> = BTreeMap::new();
    for r in &rows {
        let id: usize = r[0].parse().unwrap();
        let v = if r[3] == "shape" { if held.contains_key(&id) { "same through another" } else { "never ran" } } else { functions[&id] };
        let e = sum.entry((r[3], v)).or_default();
        *e = (e.0 + 1, e.1 + r[4].parse::<usize>().unwrap());
        let _ = writeln!(o, "{}\t{}\t{}\t{}\t{v}\t{}\t{}", r[1], r[2], r[3], r[4], good.get(&id).unwrap_or(&0), bad.get(&id).map_or("", |s| s));
    }
    std::fs::write(logs.join("compared.tsv"), o).unwrap();
    sum.iter().for_each(|((k, v), n)| println!("{k}\t{v}\t{} items\t{} lines", n.0, n.1));
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let v: Vec<&str> = a.iter().map(String::as_str).collect();
    let world = |root: &str, dirs: &[&str]| world::World::read(&dirs.iter().map(|d| Path::new(root).join(d)).collect::<Vec<PathBuf>>());
    match &v[..] {
        ["write", root, out, dirs @ ..] if !dirs.is_empty() => write(&world(root, dirs), Path::new(root), Path::new(out)),
        ["compare", root, copy, dirs @ ..] if !dirs.is_empty() => compare(&world(root, dirs), Path::new(root), Path::new(copy)),
        ["report", copy, logs] => report(Path::new(copy), Path::new(logs)),
        ["show", root, places, dirs @ ..] if !dirs.is_empty() => {
            let w = world(root, dirs);
            let ts = types::Types::new(&w);
            let p = program::Program::make(&ts, false);
            for id in (0..w.items.len()).filter(|i| places.split(',').any(|x| x == w.place(Path::new(root), *i))) {
                println!("// {}: {}\n{}", w.place(Path::new(root), id), if p.kept.contains(&id) { "holds".into() } else { reasons(&p, cause(&ts, &p, id)).into_iter().collect::<Vec<_>>().join(" | ") }, p.text(id));
            }
        }
        ["known", root, file, case, dirs @ ..] if !dirs.is_empty() => {
            let w = world(root, dirs);
            let (text, hit, of) = marks::judge(&w, Path::new(root), &marks::find(&w), &std::fs::read_to_string(file).expect("the list of causes"), case);
            println!("{text}{case}: {hit} of {of}");
        }
        _ => {
            eprintln!("{HOW}");
            std::process::exit(2);
        }
    }
}
