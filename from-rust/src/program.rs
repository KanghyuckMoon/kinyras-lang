//! Puts the written items together into one Kinyras program and leaves out what does not hold: items that use something that
//! could not be written, and items the Kinyras checker refuses.
use crate::translate::{self, Done, Gap};
use crate::types::Types;
use crate::world::{Id, What};
use kinyras::{check, run, syntax};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub struct Program {
    pub done: Vec<Done>,
    /// Those that are in the program
    pub kept: BTreeSet<Id>,
    pub names: HashMap<Id, String>,
    /// Why an item was left out although it was written: what it uses, or what the checker said
    pub out: BTreeMap<Id, String>,
    /// Those that use files, the clock or something else outside
    pub acts: HashSet<Id>,
}

/// Whether a text calls something that only an act may call
fn outside(text: &str) -> bool {
    kinyras::text::OPS.iter().filter(|o| o.act).any(|o| text.match_indices(&format!("{}(", o.name)).any(|(k, _)| !text[..k].ends_with(|c: char| c.is_alphanumeric() || "_.\u{2}".contains(c))))
}
/// Those that call it, directly or through others
fn acts(done: &[Done]) -> HashSet<Id> {
    let mut users: HashMap<Id, Vec<Id>> = HashMap::new();
    for (i, d) in done.iter().enumerate() {
        d.uses.iter().for_each(|u| users.entry(*u).or_default().push(i));
    }
    let mut todo: Vec<Id> = (0..done.len()).filter(|i| outside(&done[*i].text)).collect();
    let mut r: HashSet<Id> = todo.iter().copied().collect();
    while let Some(i) = todo.pop() {
        todo.extend(users.get(&i).into_iter().flatten().filter(|u| r.insert(**u)));
    }
    r
}

/// Items that call themselves, directly or through others
fn circles(done: &[Done], on: &BTreeSet<Id>) -> HashSet<Id> {
    // whoever is left after taking away, again and again, what uses nothing that is left
    let mut left: HashMap<Id, usize> = on.iter().map(|i| (*i, done[*i].uses.iter().filter(|u| on.contains(u)).count())).collect();
    let mut users: HashMap<Id, Vec<Id>> = HashMap::new();
    for i in on {
        for u in done[*i].uses.iter().filter(|u| on.contains(u)) {
            users.entry(*u).or_default().push(*i);
        }
    }
    let mut free: Vec<Id> = left.iter().filter(|x| *x.1 == 0).map(|x| *x.0).collect();
    while let Some(i) = free.pop() {
        left.remove(&i);
        for u in users.get(&i).into_iter().flatten() {
            if let Some(n) = left.get_mut(u) {
                *n -= 1;
                if *n == 0 {
                    free.push(*u);
                }
            }
        }
    }
    // of those, the ones on a circle and not only above one
    let within: HashSet<Id> = left.into_keys().collect();
    let mut r = HashSet::new();
    for i in &within {
        let (mut seen, mut todo) = (HashSet::new(), vec![*i]);
        'search: while let Some(j) = todo.pop() {
            for u in done[j].uses.iter().filter(|u| within.contains(u)) {
                if u == i {
                    r.insert(*i);
                    break 'search;
                }
                if seen.insert(*u) {
                    todo.push(*u);
                }
            }
        }
    }
    r
}

impl Program {
    pub fn make(ts: &Types, say: bool) -> Program {
        let n = ts.w.items.len();
        let done: Vec<Done> = (0..n).map(|id| translate::item(ts, id, false)).collect();
        let mut p = Program { done, kept: BTreeSet::new(), names: HashMap::new(), out: BTreeMap::new(), acts: HashSet::new() };
        p.acts = acts(&p.done);
        for i in &p.acts {
            if !matches!(ts.w.items[*i].what, What::Fn(_) | What::Method { .. } | What::Trait(_) | What::Impl { .. }) {
                p.done[*i].gaps.push(Gap { language: true, what: "a constant that uses files or the clock".into(), line: ts.w.items[*i].lines.0 });
            }
        }
        p.kept = (0..n).filter(|i| p.done[*i].gaps.is_empty() && !p.done[*i].text.is_empty() && ts.vec_like(*i).is_none()).collect();
        let shapes: BTreeSet<Id> = p.kept.iter().filter(|i| matches!(ts.w.items[**i].what, What::Struct(_) | What::Enum(_) | What::Trait(_))).copied().collect();
        for i in circles(&p.done, &p.kept) {
            // a shape may hold itself in a list
            if !shapes.contains(&i) {
                p.done[i].gaps.push(Gap { language: true, what: "recursion".into(), line: ts.w.items[i].lines.0 });
                p.kept.remove(&i);
            }
        }
        let mut second = HashSet::new();
        loop {
            p.close(ts);
            p.name(ts);
            let bad = p.check(false);
            if say {
                eprintln!("{} items, {} refused", p.kept.len(), bad.len());
            }
            if bad.is_empty() {
                return p;
            }
            for (i, why) in bad {
                // open decimals may have been f64
                if second.insert(i) {
                    let d = translate::item(ts, i, true);
                    if d.gaps.is_empty() && d.text != p.done[i].text {
                        p.done[i] = d;
                        continue;
                    }
                }
                p.kept.remove(&i);
                p.out.insert(i, why);
            }
        }
    }

    /// Takes out what uses something that is not in the program
    fn close(&mut self, ts: &Types) {
        loop {
            let bad: Vec<(Id, Id)> = self.kept.iter().filter_map(|i| self.done[*i].uses.iter().find(|u| !self.kept.contains(u) && ts.vec_like(**u).is_none()).map(|u| (*i, *u))).collect();
            if bad.is_empty() {
                return;
            }
            for (i, u) in bad {
                self.kept.remove(&i);
                self.out.insert(i, format!("uses {}", ts.w.items[u].name));
            }
        }
    }

    /// Short names where they are free. Otherwise with the type, the module and the crate in front, until they differ
    fn name(&mut self, ts: &Types) {
        let w = ts.w;
        let mut all: HashMap<String, Vec<Id>> = HashMap::new();
        let long = |id: Id, k: usize| {
            let i = &w.items[id];
            let mut parts = vec![i.name.trim_start_matches("r#").to_string()];
            if let What::Method { owner, .. } | What::Const { owner: Some(owner), .. } = &i.what {
                if let syn::Type::Path(p) = &**owner {
                    let o = p.path.segments.last().unwrap().ident.to_string();
                    parts.push(if matches!(i.what, What::Const { .. }) { o } else { snake(&o) });
                }
            }
            parts.extend(i.at.iter().rev().take(k).cloned());
            let shape = matches!(i.what, What::Struct(_) | What::Enum(_) | What::Trait(_));
            parts.reverse();
            if shape { parts.iter().map(|p| camel(p)).collect::<String>() } else if matches!(i.what, What::Const { .. }) { parts.join("_").to_uppercase() } else { parts.join("_") }
        };
        // names of the language are taken
        let words: HashSet<&str> = ["V", "PI", "TAU", "MAX", "MIN", "SQRT_2", "FRAC_PI_2", "INFINITY", "Some", "None", "Option", "Vec", "String", "point", "dir",
            // of the head of an exported file
            "vadd", "vsub", "vmul", "vdiv", "vscale", "vover", "vneg", "sort_keys", "rng_next", "rng_new", "rng_rand", "together", "tables", "kin_truth", "kin_index", "Word", "KinCast", "KinNarrow"].into_iter().collect();
        self.kept.iter().for_each(|i| all.entry(long(*i, 0)).or_default().push(*i));
        for k in 0..6 {
            let clash: Vec<String> = all.iter().filter(|(n, v)| v.len() > 1 || words.contains(n.as_str()) || translate::taken(n)).map(|x| x.0.clone()).collect();
            for n in clash {
                for i in all.remove(&n).unwrap() {
                    all.entry(long(i, k + 1)).or_default().push(i);
                }
            }
        }
        self.names = all.into_iter().flat_map(|(n, v)| v.into_iter().enumerate().map(move |(k, i)| (i, if k == 0 { n.clone() } else { format!("{n}_{k}") }))).collect();
    }

    /// The text of an item with the names filled in
    pub fn text(&self, id: Id) -> String {
        let mut o = String::new();
        for (k, part) in self.done[id].text.split(['\u{1}', '\u{2}']).enumerate() {
            o += if k % 2 == 1 { self.names.get(&part.parse().unwrap()).map_or("?", |s| s) } else { part };
        }
        if self.acts.contains(&id) {
            let at = if o.starts_with("value ") { 0 } else { o.find("\nvalue ").map_or(0, |k| k + 1) };
            o.replace_range(at..at + "value".len(), "act");
        }
        indent(&o)
    }

    /// The whole program, read and checked
    pub fn checked(&self) -> check::Program {
        let text = self.kept.iter().map(|i| self.text(*i)).collect::<Vec<_>>().join("\n");
        let mut files = run::sources(&[]).unwrap();
        files.push(run::Source { name: "all".into(), text });
        run::parse(&files).expect("the items were checked one by one")
    }

    /// What the checker refuses. `own`: every item gets its own copies of the values of the standard library that take `any`,
    /// so that a mistake inside one of them has the item's place
    fn check(&self, own: bool) -> BTreeMap<Id, String> {
        let std = run::sources(&[]).unwrap().remove(0);
        let mut files = vec![(0u16, syntax::read(0, &std.text).map_err(|_| ()).unwrap())];
        let mut bad = BTreeMap::new();
        let mut ids = vec![0];
        let any: Vec<(&str, &str)> = std.text.lines().filter(|l| l.starts_with("value ") && l.contains(": any") && l.ends_with('}')).map(|l| (l[6..].split('(').next().unwrap(), l)).collect();
        for i in &self.kept {
            let k = ids.len() as u16;
            let mut text = self.text(*i);
            for (n, l) in any.iter().filter(|_| own) {
                let new = replace_call(&text, n, &format!("{n}_{i}"));
                if new != text {
                    text = new + &replace_call(l, n, &format!("{n}_{i}")) + "\n";
                }
            }
            match syntax::read(k, &text) {
                Ok(d) => files.push((k, d)),
                Err(e) => _ = bad.insert(*i, format!("{} {} [{}]", e.code, e.what, e.why)),
            }
            ids.push(*i);
        }
        if !bad.is_empty() {
            return bad;
        }
        if let Err(v) = check::program(&files, false, false) {
            if !own && v.iter().any(|e| e.pos.file == 0) {
                return self.check(true);
            }
            for e in v {
                if e.pos.file == 0 {
                    eprintln!("in std.kin: {}", e.what);
                    continue;
                }
                bad.entry(ids[e.pos.file as usize]).or_insert(format!("{} {} [{}]", e.code, e.what, e.why));
            }
        }
        bad
    }
}

/// `clamp(` becomes `clamp_7(`, but not `my_clamp(`
fn replace_call(s: &str, from: &str, to: &str) -> String {
    let find = format!("{from}(");
    let (mut o, mut rest) = (String::new(), s);
    while let Some(k) = rest.find(&find) {
        let free = !rest[..k].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        o += &rest[..k];
        o += if free { to } else { from };
        o.push('(');
        rest = &rest[k + find.len()..];
    }
    o + rest
}

fn snake(s: &str) -> String {
    let mut o = String::new();
    for (k, c) in s.chars().enumerate() {
        if c.is_uppercase() && k > 0 && !o.ends_with('_') && !s[..k].ends_with(|c: char| c.is_uppercase()) {
            o.push('_');
        }
        o.extend(c.to_lowercase());
    }
    o
}
fn camel(s: &str) -> String {
    s.split('_').map(|p| p[..1.min(p.len())].to_uppercase() + &p[1.min(p.len())..]).collect()
}

/// Four spaces for every open bracket at the start of a line
pub fn indent(s: &str) -> String {
    let mut o = String::new();
    let mut deep = 0i32;
    for l in s.lines() {
        let l = l.trim();
        if l.is_empty() {
            continue;
        }
        let code = if l.starts_with("//") { "" } else { l };
        let (mut low, mut d, mut quoted) = (0, 0, false);
        for c in code.chars() {
            match c {
                '"' => quoted = !quoted,
                '{' | '(' | '[' if !quoted => d += 1,
                '}' | ')' | ']' if !quoted => {
                    d -= 1;
                    low = low.min(d);
                }
                _ => {}
            }
        }
        o += &"    ".repeat((deep + low).max(0) as usize);
        o += l;
        o.push('\n');
        deep += d;
    }
    o
}
