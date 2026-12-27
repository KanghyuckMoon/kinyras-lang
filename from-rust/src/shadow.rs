//! A copy of the Rust workspace in which every converted function compares itself with its conversion while the tests of the
//! workspace run. The comparing itself is in `shadow/lib.rs`; this writes the wrappers, and the doors into the exported program.
//!
//! Everything is put on the lines that are there already, so a message of rustc still names the line of the original.
use crate::program::Program;
use crate::types::Types;
use crate::world::{Id, What};
use proc_macro2::{LineColumn, Span};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::path::Path;

/// Where lines begin, to turn the places of proc-macro2 (lines, and columns in characters) into bytes
struct Bytes<'a>(&'a str, Vec<usize>);
impl<'a> Bytes<'a> {
    fn new(s: &'a str) -> Bytes<'a> {
        Bytes(s, std::iter::once(0).chain(s.match_indices('\n').map(|x| x.0 + 1)).collect())
    }
    fn at(&self, p: LineColumn) -> usize {
        let from = self.1[p.line - 1];
        from + self.0[from..].chars().take(p.column).map(char::len_utf8).sum::<usize>()
    }
    fn text(&self, s: Span) -> &'a str {
        &self.0[self.at(s.start())..self.at(s.end())]
    }
}
fn src(t: impl ToTokens) -> String {
    t.to_token_stream().to_string()
}
/// `#[cfg(..)]` of an item, for what is written next to it
fn cfgs(a: &[syn::Attribute]) -> String {
    a.iter().filter(|a| a.path().is_ident("cfg")).map(src).collect::<Vec<_>>().concat()
}

fn copy_out(name: &syn::Ident, what: &What) -> String {
    const TO: &str = "::kin_shadow::Val::to";
    let (attrs, body, heavy) = match what {
        What::Struct(s) => {
            let v: Vec<String> = s.fields.iter().enumerate().map(|(k, f)| f.ident.as_ref().map_or(k.to_string(), |i| i.to_string())).collect();
            (&s.attrs, format!("::kin_shadow::V::L(vec![{}])", v.iter().map(|f| format!("{TO}(&self.{f})")).collect::<Vec<_>>().join(", ")), v.iter().map(|f| format!("::kin_shadow::Val::weight(&self.{f})")).collect::<Vec<_>>().join(" + "))
        }
        What::Enum(e) => {
            let arm = |k: usize, v: &syn::Variant, heavy: bool| {
                let n: Vec<String> = (0..v.fields.len()).map(|k| format!("x{k}")).collect();
                let names = v.fields.iter().enumerate().map(|(k, f)| format!("{}: x{k}", f.ident.as_ref().map_or(k.to_string(), |i| i.to_string()))).collect::<Vec<_>>().join(", ");
                let of = |f: &str| n.iter().map(|n| format!("{f}({n})")).collect::<Vec<_>>();
                let r = if heavy { of("::kin_shadow::Val::weight").into_iter().chain(["1".into()]).collect::<Vec<_>>().join(" + ") } else { format!("::kin_shadow::V::C({k}, vec![{}])", of(TO).join(", ")) };
                format!("Self::{} {{ {names} }} => {r},", v.ident)
            };
            let all = |heavy| format!("match self {{ {} }}", e.variants.iter().enumerate().map(|(k, v)| arm(k, v, heavy)).collect::<String>());
            (&e.attrs, all(false), all(true))
        }
        _ => return String::new(),
    };
    let g = match what {
        What::Struct(s) => &s.generics,
        What::Enum(e) => &e.generics,
        _ => unreachable!(),
    };
    let life = if g.lifetimes().next().is_none() { String::new() } else { format!("<{}>", g.lifetimes().map(|_| "'_").collect::<Vec<_>>().join(", ")) };
    let heavy = if heavy.is_empty() { "1".into() } else { heavy };
    format!(" {} #[allow(warnings)] impl ::kin_shadow::Val for {name}{life} {{ fn to(&self) -> ::kin_shadow::V {{ {body} }} fn weight(&self) -> usize {{ {heavy} }} }}", cfgs(attrs))
}

/// The function with its old body inside, or nothing if it cannot be wrapped
fn wrapped(ts: &Types, id: Id, b: &Bytes) -> Option<(usize, usize, String)> {
    let (sig, block, owner, output) = match &ts.w.items[id].what {
        What::Fn(f) => (&f.sig, &*f.block, None, None),
        What::Method { owner, f, output, .. } => (&f.sig, &f.block, Some(owner), output.as_ref()),
        _ => return None,
    };
    // `impl Into<String>` cannot be looked at from outside
    let hidden = sig.inputs.iter().any(|a| matches!(a, syn::FnArg::Typed(t) if src(&t.ty).split(' ').any(|w| w == "impl"))) || sig.generics.type_params().next().is_some();
    if hidden || sig.constness.is_some() || sig.unsafety.is_some() {
        return None;
    }
    // The trait around the old body has the lifetimes of the block around the method, which cannot be named from inside it
    let mut lives: Vec<String> = Vec::new();
    if let Some(o) = &owner {
        src(o).split(' ').filter(|w| w.starts_with('\'') && !["'_", "'static"].contains(w)).for_each(|w| if !lives.contains(&w.to_string()) { lives.push(w.into()) });
    }
    let named = owner.map(src);
    let life = |l: &str| if lives.is_empty() { String::new() } else { format!("<{}>", lives.iter().map(|x| if l.is_empty() { x.as_str() } else { l }).collect::<Vec<_>>().join(", ")) };
    let owner = named.as_ref().map(|o| o.split(' ').map(|w| if w.starts_with('\'') && w != "'static" { "'_" } else { w }).collect::<Vec<_>>().join(" "));
    let own = |s: String| output.map_or(s.clone(), |o| s.replace("Self :: Output", &src(o)));
    let mut names = Vec::new();
    let mut outer = Vec::new();
    for (k, a) in sig.inputs.iter().enumerate() {
        match a {
            syn::FnArg::Receiver(r) => {
                let mut r = r.clone();
                if r.reference.is_none() {
                    r.mutability = None;
                }
                outer.push(src(r));
                names.push("self".to_string());
            }
            syn::FnArg::Typed(t) => {
                outer.push(format!("kin_p{k}: {}", src(&t.ty)));
                names.push(format!("kin_p{k}"));
            }
        }
    }
    let lent: Vec<usize> = ts.sig(id).params.iter().enumerate().filter(|p| p.1.inout).map(|p| p.0).collect();
    let (g, w, ret) = (src(&sig.generics), src(&sig.generics.where_clause), src(&sig.output));
    let inner: String = sig.inputs.iter().map(|a| src(a) + ", ").collect();
    let (outer, name) = (outer.join(", "), &sig.ident);
    let body = b.text(block.brace_token.span.join());
    let old = match &owner {
        None => format!("#[allow(warnings)] fn kin_old {g}({inner}) {ret} {w} {body}"),
        Some(o) => format!("#[allow(warnings)] trait KinOld{}: Sized {{ fn kin_old {g}({outer}) {ret} {w}; }} #[allow(warnings)] impl{} KinOld{} for {} {{ fn kin_old {g}({inner}) {ret} {w} {body} }}", life(""), life(""), life(""), if lives.is_empty() { o } else { named.as_ref().unwrap() }),
    };
    let call = |again: bool| {
        let v: Vec<String> = names.iter().enumerate().map(|(k, n)| if again && lent.contains(&k) { format!("&mut *{n}") } else { n.clone() }).collect();
        match &owner {
            None => format!("kin_old({})", v.join(", ")),
            Some(o) => format!("<{o} as KinOld{}>::kin_old({})", life("'_"), v.join(", ")),
        }
    };
    let each = |f: &str| names.iter().map(|n| format!("::kin_shadow::Val::{f}(&{n})")).collect::<Vec<_>>();
    let weight = each("weight").into_iter().chain(["0".into()]).collect::<Vec<_>>().join(" + ");
    let after: Vec<String> = lent.iter().map(|k| format!("::kin_shadow::Val::to(&{})", names[*k])).collect();
    let new = format!(
        "fn {name} {g}({outer}) {ret} {w} {{ {old} let Some(kin_call) = ::kin_shadow::take({id}, || {weight}, || vec![{}]) else {{ return {}; }}; let kin_ret = {}; ::kin_shadow::compare(kin_call, ::kin_shadow::Val::to(&kin_ret), vec![{}]); kin_ret }}",
        each("to").join(", "),
        call(false),
        call(true),
        after.join(", ")
    );
    Some((b.at(sig.fn_token.span.start()), b.at(block.brace_token.span.close().end()), own(new)))
}

/// Every type that a converted signature or constant mentions
fn shapes(ts: &Types, p: &Program) -> BTreeSet<Id> {
    let mut out = BTreeSet::new();
    for id in &p.kept {
        let i = &ts.w.items[*id];
        match &i.what {
            What::Fn(_) | What::Method { .. } => {
                let s = ts.sig(*id);
                s.params.iter().map(|p| &p.ty).chain([&s.ret]).for_each(|t| ts.shapes(t, &mut out));
            }
            What::Const { ty, owner, .. } => ts.shapes(&ts.ty(&i.at, owner.as_deref(), ty), &mut out),
            _ => {}
        }
    }
    out
}

fn put(path: &Path, text: &str) {
    if std::fs::read_to_string(path).ok().as_deref() != Some(text) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// Writes the copy of the workspace `root` into `to`, which already holds a plain copy. Returns the functions that are wrapped
pub fn write(ts: &Types, p: &Program, root: &Path, to: &Path, skip: &BTreeSet<Id>) -> BTreeSet<Id> {
    let w = ts.w;
    let mut edits: BTreeMap<usize, Vec<(usize, usize, String)>> = BTreeMap::new();
    let texts: Vec<Bytes> = w.files.iter().map(|f| Bytes::new(&f.text)).collect();
    let mut on = BTreeSet::new();
    for id in shapes(ts, p) {
        let i = &w.items[id];
        let name = match &i.what {
            What::Struct(s) => &s.ident,
            What::Enum(s) => &s.ident,
            _ => continue,
        };
        let at = texts[i.file].at(i.span.end());
        edits.entry(i.file).or_default().push((at, at, copy_out(name, &i.what)));
    }
    // an act would do everything twice
    for id in p.kept.iter().filter(|i| !skip.contains(i) && !p.done[**i].open && !p.acts.contains(i)) {
        let i = &w.items[*id];
        if i.made {
            continue;
        }
        let b = &texts[i.file];
        if let What::Const { owner: None, .. } = &i.what {
            let at = b.at(i.span.end());
            edits.entry(i.file).or_default().push((at, at, format!(" #[cfg(test)] #[test] #[allow(warnings)] fn kin_constant_{id}() {{ ::kin_shadow::constant({id}, ::kin_shadow::Val::to(&{})); }}", i.name)));
            on.insert(*id);
        } else if let Some(e) = wrapped(ts, *id, b) {
            edits.entry(i.file).or_default().push(e);
            on.insert(*id);
        }
    }
    let mut touched = BTreeSet::new();
    for (k, f) in w.files.iter().enumerate() {
        let mut t = f.text.clone();
        if let Some(v) = edits.get_mut(&k) {
            touched.insert(f.krate.clone());
            v.sort_by_key(|e| (e.0, e.1));
            for (a, b, s) in v.iter().rev() {
                t.replace_range(*a..*b, s);
            }
        }
        put(&to.join(f.path.strip_prefix(root).unwrap()), &t);
    }
    let own = to.join("core/kin-shadow");
    for (k, dir) in &w.crates {
        let rel = dir.strip_prefix(root).unwrap().join("Cargo.toml");
        let mut t = std::fs::read_to_string(root.join(&rel)).unwrap().replace("\r\n", "\n");
        if touched.contains(k) {
            let line = format!("kin-shadow = {{ path = {:?} }}\n", own);
            match t.find("[dependencies]\n") {
                Some(at) => t.insert_str(at + "[dependencies]\n".len(), &line),
                None => t += &format!("\n[dependencies]\n{line}"),
            }
        }
        put(&to.join(rel), &t);
    }
    // the crates of the program that its errors come from, in the versions that it has
    let whole = std::fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    let (mut needs, mut errors) = (String::new(), String::new());
    let (kin, doors) = doors(ts, p);
    for (name, error, plain) in [
        ("anyhow", "impl Val for anyhow::Error { fn to(&self) -> V { V::S(self.to_string()) } }\n", "anyhow = \"1\""),
        ("serde_json", "said!(serde_json::Error);\nimpl Val for serde_json::Value { fn to(&self) -> V { V::S(self.to_string()) } fn weight(&self) -> usize { match self { serde_json::Value::Array(v) => 1 + v.iter().map(|x| x.weight()).sum::<usize>(), serde_json::Value::Object(m) => 1 + m.values().map(|x| x.weight()).sum::<usize>(), _ => 1 } } }\nimpl Kin for serde_json::Value { fn of(v: &V) -> Self { let V::S(i) = v else { panic!(\"door\") }; serde_json::from_str(i).expect(\"door\") } fn out(&self) -> V { V::S(self.to_string()) } }\nimpl Kin for serde_json::Map<String, serde_json::Value> { fn of(v: &V) -> Self { let v: Vec<(String, serde_json::Value)> = Kin::of(v); v.into_iter().collect() } fn out(&self) -> V { self.to() } }\nimpl Val for serde_json::Map<String, serde_json::Value> { fn to(&self) -> V { V::L(self.iter().map(|x| V::L(vec![V::S(x.0.clone()), x.1.to()])).collect()) } }\n", "serde_json = { version = \"1\", features = [\"float_roundtrip\"] }"),
        ("toml", "said!(toml::de::Error toml::ser::Error);\n", "toml = \"0.8\""),
        ("serde", "", "serde = { version = \"1\", features = [\"derive\"] }"),
    ] {
        let here = whole.lines().any(|l| l.split(['=', '.']).next().unwrap().trim() == name);
        if here || kin.contains(&format!("{name}::")) {
            needs += plain;
            needs.push('\n');
            errors += error;
        }
    }
    put(&own.join("Cargo.toml"), &format!("[package]\nname = \"kin-shadow\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\npath = \"src/lib.rs\"\ntest = false\ndoctest = false\n\n[dependencies]\n{needs}"));
    put(&own.join("src/lib.rs"), &include_str!("../shadow/lib.rs").replace("//@errors\n", &errors));
    put(&own.join("src/all_kin.rs"), &kin);
    put(&own.join("src/doors.rs"), &doors);
    on
}

/// The exported program that tells which functions ran, and a door to each of them
fn doors(ts: &Types, p: &Program) -> (String, String) {
    let text = kinyras::rust_out::export(&p.checked(), false, false);
    let ids: HashMap<&str, Id> = p.names.iter().filter(|n| p.kept.contains(n.0)).map(|(i, n)| (n.as_str(), *i)).collect();
    let tree = syn::parse_file(&text).unwrap_or_else(|e| panic!("Rust written by Kinyras: {e} at {:?}: {}", e.span().start(), text.lines().nth(e.span().start().line - 1).unwrap_or_default()));
    let b = Bytes::new(&text);
    let mut enter = Vec::new();
    let mut o = format!("use crate::{{Kin, V, kin}};\nuse kin::*;\npub const MOST: usize = {};\n", ts.w.items.len());
    let mut arms = String::new();
    for i in &tree.items {
        match i {
            syn::Item::Struct(s) if ids.contains_key(s.ident.to_string().as_str()) => {
                let f: Vec<String> = s.fields.iter().map(|f| f.ident.as_ref().unwrap().to_string()).collect();
                let of: String = f.iter().enumerate().map(|(k, f)| format!("{f}: Kin::of(&i[{k}]), ")).collect();
                let out: String = f.iter().map(|f| format!("self.{f}.out(), ")).collect();
                let _ = writeln!(o, "impl Kin for {} {{ fn of(v: &V) -> Self {{ let V::L(i) = v else {{ panic!(\"door\") }}; Self {{ {of} }} }} fn out(&self) -> V {{ V::L(vec![{out}]) }} }}", s.ident);
            }
            syn::Item::Enum(e) if ids.contains_key(e.ident.to_string().as_str()) => {
                let (mut of, mut out) = (String::new(), String::new());
                for (k, v) in e.variants.iter().enumerate() {
                    let f: Vec<String> = v.fields.iter().enumerate().map(|(k, f)| f.ident.as_ref().map_or(k.to_string(), |i| i.to_string())).collect();
                    let _ = write!(of, "{k} => Self::{} {{ {} }}, ", v.ident, f.iter().enumerate().map(|(k, f)| format!("{f}: Kin::of(&i[{k}])")).collect::<Vec<_>>().join(", "));
                    let _ = write!(out, "Self::{} {{ {} }} => V::C({k}, vec![{}]), ", v.ident, f.iter().enumerate().map(|(k, f)| format!("{f}: x{k}")).collect::<Vec<_>>().join(", "), (0..f.len()).map(|k| format!("x{k}.out()")).collect::<Vec<_>>().join(", "));
                }
                let _ = writeln!(o, "impl Kin for {} {{ fn of(v: &V) -> Self {{ let V::C(k, i) = v else {{ panic!(\"door\") }}; match k {{ {of} _ => panic!(\"door\") }} }} fn out(&self) -> V {{ match self {{ {out} }} }} }}", e.ident);
            }
            syn::Item::Fn(f) if matches!(f.vis, syn::Visibility::Public(_)) => {
                let n = f.sig.ident.to_string();
                let Some(id) = ids.get(n.as_str()).or_else(|| ids.get(n.strip_suffix('_')?)) else { continue };
                enter.push((b.at(f.block.brace_token.span.open().end()), *id));
                let (mut make, mut give, mut lent) = (String::new(), Vec::new(), String::new());
                for (k, a) in f.sig.inputs.iter().enumerate() {
                    let syn::FnArg::Typed(a) = a else { continue };
                    let (own, by) = match &*a.ty {
                        syn::Type::Reference(r) => match &*r.elem {
                            syn::Type::Slice(s) => (format!("Vec<{}>", src(&s.elem)), if r.mutability.is_some() { "&mut " } else { "&" }),
                            syn::Type::Path(p) if p.path.is_ident("str") => ("String".into(), if r.mutability.is_some() { "&mut " } else { "&" }),
                            t => (src(t), if r.mutability.is_some() { "&mut " } else { "&" }),
                        },
                        t => (src(t), ""),
                    };
                    let _ = write!(make, "let mut p{k}: {own} = Kin::of(&a[{k}]); ");
                    give.push(format!("{by}p{k}"));
                    if by == "&mut " {
                        let _ = write!(lent, "p{k}.out(), ");
                    }
                }
                let _ = writeln!(o, "fn d{id}(a: &[V]) -> (V, Vec<V>) {{ {make} let r = kin::{n}({}).out(); (r, vec![{lent}]) }}", give.join(", "));
                let _ = write!(arms, "{id} => d{id}(a), ");
            }
            _ => {}
        }
    }
    let _ = writeln!(o, "pub fn call(id: u32, a: &[V]) -> (V, Vec<V>) {{ match id {{ {arms} _ => panic!(\"no door\") }} }}");
    let mut t = text.clone();
    enter.sort_unstable();
    for (at, id) in enter.iter().rev() {
        t.insert_str(*at, &format!(" crate::enter({id});"));
    }
    (t, o)
}
