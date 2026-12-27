//! `trait` and `impl` written with what the language already has. A method is a value named `Shape::method`. A trait is a choice of every
//! shape that has it, so nothing has to be looked up while the program runs and a value stays a value; a call through the trait looks at
//! which shape it is. Where the shape is known, `check` calls its own method and makes a value that takes the trait once for that shape.
use crate::Fail;
use crate::syntax::*;
use crate::tir::{E, Func, K, S};
use std::collections::{BTreeSet, HashMap, HashSet};

type R<X> = Result<X, Fail>;

#[derive(Clone, Debug)]
pub struct Trait {
    pub name: String,
    pub pos: Pos,
    /// `as rust "path"`: exported Rust implements this trait
    pub rust: Option<String>,
    pub methods: Vec<Sign>,
    /// The shapes, in the order of the alternatives
    pub shapes: Vec<String>,
}
/// A method as the trait declares it
#[derive(Clone, Debug)]
pub struct Sign {
    pub name: String,
    /// Name, and the integer of Rust where `int` stands for another than i64
    pub params: Vec<(String, Option<String>)>,
    pub ret: Option<String>,
}

pub struct Open {
    pub files: Vec<(u16, Vec<Decl>)>,
    pub traits: Vec<Trait>,
    /// Names of methods
    pub methods: HashSet<String>,
}

fn bad(pos: Pos, what: String, why: &str, fix: impl Into<String>) -> Fail {
    Fail::new(pos, "K058", what, why, fix)
}
fn value(d: &Decl) -> &Value {
    let What::Value(v) = &d.what else { unreachable!("the parser lets nothing else into a trait") };
    v
}
/// How a method is called, without the names of its parameters
fn form(d: &Decl) -> String {
    let v = value(d);
    let p: Vec<String> = v.params.iter().filter(|p| p.name != UNSEEN).map(|p| if p.name == "self" { format!("{}self", if p.inout { "&mut " } else { "" }) } else { format!("{}{}", if p.inout { "&mut " } else { "" }, p.ty) }).collect();
    format!("({}){}", p.join(", "), v.ret.as_ref().map_or(String::new(), |t| format!(" -> {t}")))
}
fn names(t: &Ty, n: &str) -> bool {
    match t {
        Ty::Name(x) => x == n,
        Ty::List(t) | Ty::Opt(t) | Ty::Array(t, _) | Ty::Ref(t) | Ty::Arc(t) => names(t, n),
        Ty::Tuple(v) => v.iter().any(|t| names(t, n)),
        Ty::Map(k, v) => names(k, n) || v.as_ref().is_some_and(|v| names(v, n)),
    }
}

/// Everything in the files, without `trait` and `impl`
pub fn open(files: &[(u16, Vec<Decl>)]) -> Result<Open, Vec<Fail>> {
    let all = || files.iter().flat_map(|f| &f.1);
    let mut out = Open { files: Vec::new(), traits: Vec::new(), methods: HashSet::new() };
    if !all().any(|d| matches!(d.what, What::Trait(..) | What::Impl(..))) {
        out.files = files.to_vec();
        return Ok(out);
    }
    let mut fails = Vec::new();
    let shapes: Vec<String> = all().filter(|d| matches!(d.what, What::Shape(_) | What::Choice(_))).map(|d| d.name.clone()).collect();
    let traits: Vec<String> = all().filter(|d| matches!(d.what, What::Trait(..))).map(|d| d.name.clone()).collect();
    for d in all() {
        let What::Impl(of, v) = &d.what else { continue };
        out.methods.extend(v.iter().filter(|m| value(m).params.first().is_some_and(|p| p.name == "self")).map(|m| m.name.rsplit("::").next().unwrap().to_string()));
        if !shapes.contains(&d.name) {
            let fix = if traits.contains(&d.name) { "write the method in the trait, with a body: every shape that has the trait gets it".into() } else { near(&d.name, &shapes).map_or("write the shape first: value Name { field: type }".into(), |y| format!("did you mean `{y}`?")) };
            fails.push(Fail::new(d.pos, "K005", format!("there is no shape named `{}`", d.name), "methods belong to a shape or a choice of this program", fix));
        }
        if let Some((t, pos)) = of.as_ref().filter(|x| !traits.contains(&x.0)) {
            fails.push(Fail::new(*pos, "K005", format!("there is no trait named `{t}`"), "`impl Trait for Shape` gives a shape the methods of a trait", near(t, &traits).map_or(format!("write it first: trait {t} {{ value method(self) -> type; }}"), |y| format!("did you mean `{y}`?"))));
        }
    }
    for (file, v) in files {
        let mut mine = Vec::new();
        for d in v {
            match &d.what {
                What::Impl(_, v) => mine.extend(v.iter().cloned()),
                What::Trait(m, rust) => {
                    let has: Vec<(&Decl, &Vec<Decl>)> = all().filter_map(|x| match &x.what { What::Impl(Some((t, _)), v) if *t == d.name => Some((x, v)), _ => None }).collect();
                    match one(d, m, rust, &has, &mut mine) {
                        Ok(t) => {
                            out.methods.extend(t.methods.iter().map(|m| m.name.clone()));
                            out.traits.push(t);
                        }
                        Err(e) => fails.push(e),
                    }
                }
                _ => mine.push(d.clone()),
            }
        }
        out.files.push((*file, mine));
    }
    if fails.is_empty() { Ok(out) } else { Err(fails) }
}

/// One trait and the shapes that have it. What it turns into goes to `out`
fn one(d: &Decl, methods: &[Method], rust: &Option<String>, has: &[(&Decl, &Vec<Decl>)], out: &mut Vec<Decl>) -> R<Trait> {
    let t = &d.name;
    let mut signs = Vec::new();
    for (k, m) in methods.iter().enumerate() {
        if methods[..k].iter().any(|x| x.name == m.name) {
            return Err(Fail::new(m.pos, "K007", format!("`{t}` has two methods named `{}`", m.name), "one name has one meaning", "remove one or rename it"));
        }
        let (x, _, wide) = m.read(t)?;
        let v = value(&x);
        let own = v.params.first().is_some_and(|p| p.name == "self");
        if let Some(p) = v.params.iter().find(|p| p.name != "self" && names(&p.ty, t)) {
            return Err(bad(m.pos, format!("`{}` of `{t}` takes another `{t}` as `{}`", m.name, p.name), "called through the trait, the two could be different shapes", "take what it needs from the other one as numbers, or write a value outside the trait"));
        }
        let of = |n: &str| wide.iter().find(|w| w.0 == n).map(|w| w.1.clone());
        signs.push(Sign { name: m.name.clone(), params: v.params.iter().filter(|p| p.name != "self" && p.name != UNSEEN).map(|p| (p.name.clone(), of(&p.name))).collect(), ret: of("->") });
        if rust.is_some() && !own {
            return Err(bad(m.pos, format!("`{}` has no `self`", m.name), "exported Rust calls the methods of a Rust trait on a shape", "leave it out, or take self"));
        }
        if let Some(p) = v.params.iter().find(|p| p.inout && of(&p.name).is_some()) {
            return Err(bad(m.pos, format!("`{}` changes a {} of Rust", m.name, of(&p.name).unwrap()), "`int` is an i64 there", "return the number instead"));
        }
    }
    let mut shapes: Vec<String> = Vec::new();
    for (i, given) in has {
        let s = &i.name;
        if shapes.contains(s) {
            return Err(Fail::new(i.pos, "K007", format!("`{s}` gets `{t}` twice"), "one name has one meaning", "put the methods into one impl"));
        }
        let short = |d: &Decl| d.name.rsplit("::").next().unwrap().to_string();
        if let Some(x) = given.iter().find(|x| !methods.iter().any(|m| m.name == short(x))) {
            let all: Vec<String> = methods.iter().map(|m| m.name.clone()).collect();
            return Err(bad(x.pos, format!("`{t}` has no method `{}`", short(x)), "an impl of a trait only holds the methods of that trait", near(&short(x), &all).map_or(format!("put it into impl {s} {{ .. }}"), |y| format!("did you mean `{y}`?"))));
        }
        for m in methods {
            let (want, tries, _) = m.read(s)?;
            out.extend(tries);
            match given.iter().find(|x| short(x) == m.name) {
                Some(x) if form(x) != form(&want) || value(x).act && !value(&want).act => {
                    let word = |d: &Decl| if value(d).act { "act" } else { "value" };
                    return Err(bad(x.pos, format!("`{}` is not what `{t}` declares", x.name), "whoever calls it through the trait does not know which shape it is", format!("{} {}{}", word(&want), m.name, form(&want))));
                }
                Some(_) => {}
                None if m.body => out.push(want),
                None => return Err(bad(i.pos, format!("`{s}` has no `{}`", m.name), "every shape with the trait needs all methods that the trait has no body for", format!("value {}{} {{ .. }}", m.name, form(&want)))),
            }
        }
        shapes.push(s.clone());
    }
    if !shapes.is_empty() {
        out.push(Decl { pos: d.pos, name: t.clone(), what: What::Choice(shapes.iter().map(|s| (s.clone(), true, vec![("0".into(), Ty::Name(s.clone()))])).collect()), data: None, rust: None });
        for m in methods {
            let (mut x, tries, _) = m.read(t)?;
            out.extend(tries);
            let What::Value(v) = &mut x.what else { unreachable!() };
            if v.params.first().is_none_or(|p| p.name != "self") {
                continue;
            }
            v.truth = Some(ask(t, &shapes, &m.name, v, m.pos));
            v.same_said = true;
            (v.kept, v.places) = (false, None);
            // a Rust trait has its own way to be called
            if rust.is_some() { x.name = format!("{t}.{}", m.name); }
            out.push(x);
        }
    }
    Ok(Trait { name: t.clone(), pos: d.pos, rust: rust.clone(), methods: signs, shapes })
}
/// `if self is A { A::m(self as A, ..) } else { .. }`
fn ask(t: &str, shapes: &[String], m: &str, v: &Value, pos: Pos) -> Block {
    let x = |kind| Expr { pos, kind };
    let me = || Box::new(x(Kind::Name("self".into())));
    let block = |e: Expr| Block { stmts: Vec::new(), last: Some(Box::new(e)) };
    let mut all: Option<Block> = None;
    for s in shapes.iter().rev() {
        let args = v.params.iter().filter(|p| p.name != UNSEEN).map(|p| {
            let e = if p.name == "self" { x(Kind::Dot(me(), format!("{s}.0"))) } else { x(Kind::Name(p.name.clone())) };
            if p.inout { x(Kind::Mut(Box::new(e))) } else { e }
        }).collect();
        let call = block(x(Kind::Call(format!("{s}::{m}"), args, false)));
        all = Some(match all {
            None => call,
            Some(rest) => {
                let is = Pat::Pick(pos, t.into(), s.clone(), Vec::new(), true);
                block(x(Kind::If(Box::new(Cond::Yes(x(Kind::Is(me(), Box::new(is))))), call, Some(rest))))
            }
        });
    }
    all.unwrap()
}

/// For each parameter, whether the body only hands it to values of the program, which can then be made for the shape that is given
pub fn passed(v: &Value, body: &Block, known: &dyn Fn(&str) -> bool) -> Vec<bool> {
    fn look(e: &Expr, known: &dyn Fn(&str) -> bool, all: &mut HashMap<String, usize>, given: &mut HashMap<String, usize>) {
        if let Kind::Name(n) = &e.kind {
            *all.entry(n.clone()).or_default() += 1;
        }
        if let Kind::Call(f, v, _) = &e.kind {
            for a in v.iter().filter(|_| known(f)) {
                let a = if let Kind::Mut(a) | Kind::Ref(a) = &a.kind { a } else { a };
                if let Kind::Name(n) = &a.kind {
                    *given.entry(n.clone()).or_default() += 1;
                }
            }
        }
        inside(e, &mut |x| look(x, known, all, given));
    }
    let (mut all, mut given) = (HashMap::new(), HashMap::new());
    look(&Expr { pos: Pos::default(), kind: Kind::Block(body.clone()) }, known, &mut all, &mut given);
    v.params.iter().map(|p| all.get(&p.name) == given.get(&p.name)).collect()
}

/// The parameters `&mut [T]` that Rust can take as a slice, because a Rust trait says so: those of the methods of such traits, and of
/// the values that they are handed to. None of these may change how many items there are
pub fn slices(traits: &[Trait], index: &HashMap<String, usize>, funcs: &[Func]) -> Result<BTreeSet<(usize, usize)>, Vec<Fail>> {
    let mut out = BTreeSet::new();
    let list = |f: &Func, n: usize| f.params[n].1 && matches!(f.locals[f.params[n].0].ty, crate::tir::Type::List(_));
    let mut want: Vec<(usize, usize)> = Vec::new();
    for t in traits.iter().filter(|t| t.rust.is_some()) {
        for (s, m) in t.shapes.iter().flat_map(|s| t.methods.iter().map(move |m| (s, m))) {
            let k = index[&format!("{s}::{}", m.name)];
            want.extend((0..funcs[k].params.len()).filter(|n| list(&funcs[k], *n)).map(|n| (k, n)));
        }
    }
    let mut fails = Vec::new();
    while let Some((k, n)) = want.pop() {
        if !out.insert((k, n)) {
            continue;
        }
        let f = &funcs[k];
        let id = f.params[n].0;
        let me = |e: &E| matches!(e.k, K::Local(i) if i == id);
        let mut fine = true;
        let Some(body) = &f.body else { continue };
        crate::check::each(body, &mut |e| match &e.k {
            K::Call(c, v) => want.extend(v.iter().enumerate().filter(|(_, a)| matches!(&a.k, K::Mut(p) if me(p))).map(|(n, _)| (*c, n))),
            K::Mut(_) | K::Reverse(_) => {}
            _ => fine &= !e.changed().is_some_and(me),
        });
        crate::check::walk(body, &mut |s| if let S::Set(a, _) = s { fine &= !me(a) });
        if !fine {
            fails.push(bad(f.pos, format!("`{}` changes how many items `{}` has", f.name, f.locals[id].name), "a method of a Rust trait is given a part of a list there (&mut [T]), which has a fixed length", "change the items only, or return a new list"));
        }
    }
    if fails.is_empty() { Ok(out) } else { Err(fails) }
}
