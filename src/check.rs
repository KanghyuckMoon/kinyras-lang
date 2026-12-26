//! Resolves names and types. Small functions are inlined where they are called.
use crate::Fail;
use crate::syntax::*;
use crate::tir::*;
use std::collections::HashMap;
use std::rc::Rc;

type R<X> = Result<X, Fail>;

/// Everything resolved: shapes, values, checks.
pub struct Program {
    pub shapes: Vec<Shape>,
    pub funcs: Vec<Func>,
    /// name, function number
    pub checks: Vec<(String, usize)>,
    /// Values computed outside: name and parameter types
    pub outside: HashMap<usize, String>,
    pub index: HashMap<String, usize>,
}

#[derive(Clone)]
enum Bind {
    Local(Id, bool),
    Lambda(Rc<Lambda>),
}

struct Lambda {
    params: Vec<Param>,
    typed: bool,
    ret: Option<Type>,
    body: Expr,
    scope: Vec<(String, Bind)>,
}

struct Sig {
    params: Vec<(Type, bool)>,
    ret: Type,
    inline: Option<Rc<Lambda>>,
    /// `value X -> f32 { truth 0.004; }`
    constant: Option<Expr>,
}

pub struct Checker {
    shapes: Vec<Shape>,
    shape_ix: HashMap<String, usize>,
    sigs: Vec<Sig>,
    index: HashMap<String, usize>,
    zero: HashMap<usize, bool>,
}

struct Fx<'a> {
    c: &'a Checker,
    locals: Vec<Local>,
    scope: Vec<(String, Bind)>,
    ret: Type,
    /// Where `return` goes in an inlined function: label and type
    exits: Vec<(usize, Option<Type>)>,
    labels: usize,
    depth: usize,
    reads: Option<Vec<String>>,
    name: String,
}

const VECS: [&str; 3] = ["x", "y", "z"];

fn size(b: &Block) -> usize {
    fn ex(e: &Expr) -> usize {
        1 + match &e.kind {
            Kind::Neg(a) | Kind::Not(a) | Kind::Dot(a, _) | Kind::As(a, _) | Kind::Mut(a) => ex(a),
            Kind::Bin(_, a, b) | Kind::OrElse(a, b) | Kind::At(a, b) => ex(a) + ex(b),
            Kind::Call(_, v, _) | Kind::Tuple(v) | Kind::List(v) => v.iter().map(ex).sum(),
            Kind::If(c, a, b) => (match &**c { Cond::Yes(e) => ex(e), Cond::Some(_, e) => ex(e) }) + size(a) + b.as_ref().map_or(0, size),
            Kind::Block(b) => size(b),
            Kind::Shape(_, v, b) => v.iter().map(|x| ex(&x.1)).sum::<usize>() + b.as_ref().map_or(0, |b| ex(b)),
            Kind::Slice(..) | Kind::Gather(..) | Kind::Fill(..) | Kind::Lambda(..) => 1000,
            _ => 0,
        }
    }
    b.stmts.iter().map(|s| match &s.kind {
        Do::Let(_, _, _, e) | Do::Expr(e) => ex(e),
        Do::Set(a, _, b) => ex(a) + ex(b),
        _ => 1000,
    }).sum::<usize>() + b.last.as_ref().map_or(0, |e| ex(e))
}

pub fn program(files: &[(u16, Vec<Decl>)]) -> Result<Program, Vec<Fail>> {
    let mut c = Checker { shapes: Vec::new(), shape_ix: HashMap::new(), sigs: Vec::new(), index: HashMap::new(), zero: HashMap::new() };
    let all: Vec<&Decl> = files.iter().flat_map(|f| &f.1).collect();
    let mut bad = Vec::new();
    for d in &all {
        if let What::Shape(_) = &d.what {
            if c.shape_ix.insert(d.name.clone(), c.shapes.len()).is_some() {
                bad.push(Fail::new(d.pos, "K007", format!("`{}` is defined twice", d.name), "one name has one meaning", "remove one or rename it"));
            }
            c.shapes.push(Shape { name: d.name.clone(), fields: Vec::new(), defaults: Vec::new() });
        }
    }
    for d in &all {
        if let What::Shape(f) = &d.what {
            let i = c.shape_ix[&d.name];
            for (p, e) in f {
                match c.ty(&p.ty, d.pos) {
                    Ok(t) => {
                        c.shapes[i].fields.push((p.name.clone(), t));
                        c.shapes[i].defaults.push(e.clone());
                    }
                    Err(e) => bad.push(e),
                }
            }
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    // ways: use one that is not on trial if there is one, otherwise truth
    let mut ways: HashMap<&str, Vec<(&Decl, &Way)>> = HashMap::new();
    for d in &all {
        if let What::Way(w) = &d.what {
            ways.entry(&w.value).or_default().push((d, w));
        }
    }
    let mut bodies: Vec<(usize, &Decl, Option<&Block>, Vec<String>)> = Vec::new();
    let mut outside = HashMap::new();
    let mut checks = Vec::new();
    for d in &all {
        match &d.what {
            What::Value(v) => {
                let sig = (|| {
                    let params = v.params.iter().map(|p| Ok((if p.ty == Ty::Name("any".into()) { Type::Unit } else { c.ty(&p.ty, d.pos)? }, p.inout))).collect::<R<Vec<_>>>()?;
                    let open = v.params.iter().any(|p| p.ty == Ty::Name("any".into())) || v.ret == Some(Ty::Name("any".into()));
                    let ret = match &v.ret {
                        Some(t) if *t != Ty::Name("any".into()) => c.ty(t, d.pos)?,
                        _ => Type::Unit,
                    };
                    Ok((params, ret, open))
                })();
                let (params, ret, open) = match sig {
                    Ok(x) => x,
                    Err(e) => {
                        bad.push(e);
                        continue;
                    }
                };
                let mine = ways.remove(d.name.as_str()).unwrap_or_default();
                let mut forms: Vec<(String, Option<&Block>, bool)> = Vec::new();
                let chosen = mine.iter().find(|w| !w.1.trial);
                if let Some((_, w)) = chosen {
                    forms.push((d.name.clone(), w.body.as_ref().or(v.truth.as_ref()), w.outside));
                }
                if let Some(t) = &v.truth {
                    if chosen.is_none() {
                        forms.push((d.name.clone(), Some(t), false));
                    }
                    forms.push((format!("{}.truth", d.name), Some(t), false));
                }
                for (wd, w) in &mine {
                    forms.push((format!("{}.{}", d.name, wd.name), w.body.as_ref().or(v.truth.as_ref()), w.outside));
                }
                if forms.is_empty() {
                    bad.push(Fail::new(d.pos, "K012", format!("there is no way to compute `{}`", d.name), "with neither a truth nor a way there is no answer", format!("add truth {{ .. }}, or add way {}.first {{ }}", d.name)));
                    continue;
                }
                for (name, body, out) in forms {
                    let k = c.sigs.len();
                    if c.index.insert(name.clone(), k).is_some() {
                        bad.push(Fail::new(d.pos, "K007", format!("`{name}` is defined twice"), "one name has one meaning", "remove one or rename it"));
                    }
                    let mut constant = None;
                    if let (true, Some(b)) = (v.params.is_empty(), body) {
                        let simple = b.stmts.is_empty() && b.last.as_ref().is_some_and(|e| literal(e));
                        if simple {
                            constant = b.last.as_deref().cloned();
                        } else {
                            c.zero.insert(k, true);
                        }
                    }
                    let small = !out && !v.kept && !v.params.is_empty() && body.is_some_and(|b| open || size(b) < 60) && !name.contains('.');
                    let inline = small.then(|| {
                        Rc::new(Lambda { params: v.params.clone(), typed: true, ret: v.ret.as_ref().is_some_and(|t| *t != Ty::Name("any".into())).then(|| ret.clone()), body: Expr { pos: d.pos, kind: Kind::Block(body.unwrap().clone()) }, scope: Vec::new() })
                    });
                    c.sigs.push(Sig { params: params.clone(), ret: ret.clone(), inline, constant });
                    if out {
                        outside.insert(k, name.clone());
                    }
                    bodies.push((k, d, if out || open { None } else { body }, v.reads.iter().map(|r| r.0.clone()).collect()));
                }
            }
            What::Check(b) => {
                let k = c.sigs.len();
                c.sigs.push(Sig { params: Vec::new(), ret: Type::Unit, inline: None, constant: None });
                checks.push((d.name.clone(), k));
                bodies.push((k, d, Some(b), Vec::new()));
            }
            _ => {}
        }
    }
    let names: Vec<String> = c.index.keys().cloned().collect();
    for w in ways.values().flatten() {
        bad.push(Fail::new(w.0.pos, "K005", format!("there is no value named `{}`", w.1.value), "a way can only be added to an existing value", near(&w.1.value, &names).map_or("write the value first".into(), |y| format!("did you mean `{y}`?"))));
    }
    let mut funcs = Vec::new();
    for (k, d, body, reads) in bodies {
        debug_assert_eq!(k, funcs.len());
        match c.func(k, d, body, reads) {
            Ok(f) => funcs.push(f),
            Err(e) => {
                bad.push(e);
                funcs.push(Func { name: d.name.clone(), pos: d.pos, params: Vec::new(), ret: Type::Unit, kept: false, locals: Vec::new(), body: None });
            }
        }
    }
    if !bad.is_empty() {
        // several ways from the same text should not report the same mistake again and again
        let mut seen: Vec<(Pos, &str)> = Vec::new();
        bad.retain(|b| {
            let new = !seen.contains(&(b.pos, b.code));
            seen.push((b.pos, b.code));
            new
        });
        return Err(bad);
    }
    Ok(Program { shapes: c.shapes, funcs, checks, outside, index: c.index })
}

/// The number of an outside thing differs on every run. If the text could see or make that number, the same text could give different answers
fn opaque(pos: Pos, name: &str) -> Fail {
    Fail::new(pos, "K039", format!("the number inside `{name}` cannot be read, made or compared"), "the number of an outside thing differs on every run, so answers could change", "pass it to an outside value and get back the number you need")
}
fn literal(e: &Expr) -> bool {
    match &e.kind {
        Kind::Int(_) | Kind::Float(..) | Kind::Bool(_) | Kind::Str(_) => true,
        Kind::Neg(e) => literal(e),
        Kind::List(v) => !v.is_empty() && v.len() <= 3 && v.iter().all(literal),
        _ => false,
    }
}

impl Checker {
    fn ty(&self, t: &Ty, pos: Pos) -> R<Type> {
        Ok(match t {
            Ty::List(t) => Type::List(Box::new(self.ty(t, pos)?)),
            Ty::Opt(t) => Type::Opt(Box::new(self.ty(t, pos)?)),
            Ty::Tuple(v) => Type::Tuple(v.iter().map(|t| self.ty(t, pos)).collect::<R<_>>()?),
            Ty::Name(n) => match n.as_str() {
                "bool" => Type::Bool,
                "int" => Type::Int,
                "f32" => Type::F32,
                "f64" => Type::F64,
                "v2" => Type::V2,
                "v3" => Type::V3,
                "str" | "String" => Type::Str,
                _ => match self.shape_ix.get(n) {
                    Some(i) => Type::Shape(*i),
                    None => {
                        let mut all: Vec<String> = self.shape_ix.keys().cloned().collect();
                        all.extend(["bool", "int", "f32", "f64", "v2", "v3", "str"].map(String::from));
                        return Err(Fail::new(pos, "K005", format!("there is no type named `{n}`"), "types are bool, int, f32, f64, v2, v3, str, [T], T?, (A, B) and the names of shapes", near(n, &all).map_or("write the shape first: value name { field: type }".into(), |y| format!("did you mean `{y}`?"))));
                    }
                },
            },
        })
    }
    fn func(&self, k: usize, d: &Decl, body: Option<&Block>, reads: Vec<String>) -> R<Func> {
        let sig = &self.sigs[k];
        let mut f = Fx { c: self, locals: Vec::new(), scope: Vec::new(), ret: sig.ret.clone(), exits: Vec::new(), labels: 0, depth: 0, reads: (!reads.is_empty()).then_some(reads), name: d.name.clone() };
        let mut params = Vec::new();
        if let What::Value(v) = &d.what {
            for (p, (t, inout)) in v.params.iter().zip(&sig.params) {
                let id = f.local(&p.name, t.clone());
                f.locals[id].addressed = *inout;
                f.scope.push((p.name.clone(), Bind::Local(id, *inout)));
                params.push((id, *inout));
            }
        }
        let body = match body {
            None => None,
            Some(b) => {
                let want = sig.ret.clone();
                let e = f.block(b, Some(&want), None)?;
                Some(if want == Type::Unit {
                    e
                } else {
                    let pos = b.last.as_ref().map_or(d.pos, |e| e.pos);
                    if b.last.is_none() && e.ty != Type::Never {
                        return Err(Fail::new(pos, "K031", format!("`{}` ends without giving a value", d.name), format!("it must give {}", want.say(&self.shapes)), "end the body with a value and no `;`"));
                    }
                    let e = f.fit(e, &want, pos)?;
                    f.own(e)
                })
            }
        };
        Ok(Func { name: d.name.clone(), pos: d.pos, params, ret: sig.ret.clone(), kept: matches!(&d.what, What::Value(v) if v.kept), locals: f.locals, body })
    }
}

impl Fx<'_> {
    fn say(&self, t: &Type) -> String {
        t.say(&self.c.shapes)
    }
    fn local(&mut self, name: &str, ty: Type) -> Id {
        self.locals.push(Local { name: name.into(), ty, addressed: false, alias: None });
        self.locals.len() - 1
    }
    /// Anything that holds a list is copied anew: a value is always a value
    fn own(&self, e: E) -> E {
        if e.place() && !e.ty.plain(&self.c.shapes) {
            E::new(e.ty.clone(), K::Copy(Box::new(e)))
        } else {
            e
        }
    }
    fn wrong<X>(&self, pos: Pos, got: &Type, want: &Type) -> R<X> {
        let fix = match (got, want) {
            (Type::Int, Type::F32) => "convert with f32(x)".into(),
            (Type::Int | Type::F32, Type::F64) => "convert with f64(x)".into(),
            (Type::F64, Type::F32) => "convert with f32(x) (rounds to the nearest f32)".into(),
            (Type::F32 | Type::F64, Type::Int) => "convert with int(x) (drops the fraction)".into(),
            (Type::Opt(_), t) if !matches!(t, Type::Opt(_)) => "x ?? fallback, or if let Some(v) = x { }".into(),
            (t, Type::Opt(u)) if t == &**u => "wrap it: Some(x)".into(),
            _ => format!("make it give {}", self.say(want)),
        };
        Err(Fail::new(pos, "K030", format!("expected {}, found {}", self.say(want), self.say(got)), "types are never converted silently", fix))
    }
    fn fit(&self, e: E, want: &Type, pos: Pos) -> R<E> {
        if e.ty == *want || e.ty == Type::Never {
            return Ok(e);
        }
        if let (K::I(x), Type::F32) = (&e.k, want) {
            return Ok(E::new(Type::F32, K::F(*x as f32)));
        }
        if let (K::I(x), Type::F64) = (&e.k, want) {
            return Ok(E::new(Type::F64, K::D(*x as f64)));
        }
        self.wrong(pos, &e.ty, want)
    }
    fn find(&self, n: &str) -> Option<Bind> {
        self.scope.iter().rev().find(|b| b.0 == n).map(|b| b.1.clone())
    }
    fn can_change(&self, e: &E) -> bool {
        e.root().is_some_and(|r| self.scope.iter().any(|b| matches!(b.1, Bind::Local(i, true) if i == r)) || self.locals[r].alias == Some(true))
    }
    fn unknown<X>(&self, n: &str, pos: Pos, call: bool) -> R<X> {
        if ["now", "clock", "random", "env", "file"].contains(&n) {
            return Err(Fail::new(pos, "K021", format!("`{n}` cannot be read"), "it differs on every run, so no answer could be reused", "take the time or the seed as a parameter. For random numbers: rng(seed, stream) and rand(&mut r)"));
        }
        let mut all: Vec<String> = self.scope.iter().map(|b| b.0.clone()).collect();
        all.extend(self.c.index.keys().filter(|k| !k.contains('.')).cloned());
        all.extend(BUILTIN.iter().map(|x| (*x).into()));
        let hint = match n {
            "map" | "iter" | "collect" | "into_iter" | "iter_mut" => Some("gather with [for x in xs { expr }]".to_string()),
            "filter" => Some("[for x in xs { if !condition { continue; } x }]".into()),
            "fold" => Some("var a = ..; for x in xs { a = ..; } or min(for x in xs { expr })".into()),
            "windows" => Some("for i in 1..len(xs) { xs[i - 1], xs[i] }".into()),
            "find" | "position" => Some("first(for x in xs { if !condition { continue; } x })".into()),
            "size" => Some("len(xs)".into()),
            "match" => Some("write it with if and else if".into()),
            "vec" => Some("[a, b] or [x; n]".into()),
            _ => near(n, &all).map(|y| format!("did you mean `{y}`?")),
        };
        Err(Fail::new(pos, "K006", format!("unknown name `{n}`"), if call { "it is not a value that can be called, a |x| expression made here, or a built-in name" } else { "it is not a parameter, a let or a value" }, hint.unwrap_or("make it first with let or value".into())))
    }
    /// A value used several times is computed only once
    fn once(&mut self, e: E, pre: &mut Vec<S>) -> E {
        if matches!(e.k, K::Local(_) | K::F(_) | K::I(_)) || (e.place() && !e.ty.flat()) {
            return e;
        }
        let id = self.local("t", e.ty.clone());
        let l = E::local(&e.ty, id);
        pre.push(S::Let(id, e));
        l
    }
    fn expr(&mut self, x: &Expr, want: Option<&Type>) -> R<E> {
        let pos = x.pos;
        Ok(match &x.kind {
            Kind::Int(v) => {
                if want == Some(&Type::F32) { E::new(Type::F32, K::F(*v as f32)) } else if want == Some(&Type::F64) { E::new(Type::F64, K::D(*v as f64)) } else { E::new(Type::Int, K::I(*v)) }
            }
            Kind::Float(v, w) => if want == Some(&Type::F64) { E::new(Type::F64, K::D(*w)) } else { E::new(Type::F32, K::F(*v)) },
            Kind::Bool(v) => E::new(Type::Bool, K::B(*v)),
            Kind::Str(v) => E::new(Type::Str, K::S(v.clone())),
            Kind::None => match want {
                Some(t @ Type::Opt(_)) => E::new(t.clone(), K::None),
                _ => return Err(Fail::new(pos, "K032", "the type of this None is unknown", "nothing before it decides the type", "write the type: let x: T? = None;")),
            },
            Kind::Name(n) => return self.name(n, pos, want),
            Kind::Neg(a) => {
                let a = self.expr(a, want)?;
                if !matches!(a.ty, Type::Int | Type::F32 | Type::F64 | Type::V2 | Type::V3) {
                    return self.wrong(pos, &a.ty, &Type::F32);
                }
                E::new(a.ty.clone(), K::Neg(Box::new(a)))
            }
            Kind::Not(a) => {
                let a = self.expr(a, Some(&Type::Bool))?;
                let a = self.fit(a, &Type::Bool, pos)?;
                E::new(Type::Bool, K::Not(Box::new(a)))
            }
            Kind::Bin(op, a, b) => return self.bin(*op, a, b, pos, want),
            Kind::OrElse(a, b) => {
                let wa = want.map(|t| Type::Opt(Box::new(t.clone())));
                let a = self.expr(a, wa.as_ref())?;
                let Type::Opt(t) = a.ty.clone() else {
                    return Err(Fail::new(pos, "K030", format!("the left side of `??` is {}, which always has a value", self.say(&a.ty)), "`??` is only for a value that may be missing (T?)", "remove `??` and what follows"));
                };
                let mut pre = Vec::new();
                let a = self.once(a, &mut pre);
                let b = self.expr(b, Some(&t))?;
                let b = self.fit(b, &t, pos)?;
                let got = self.own(E::new((*t).clone(), K::Unwrap(Box::new(a.clone()), pos)));
                let b = self.own(b);
                let e = E::new((*t).clone(), K::If(Box::new(E::new(Type::Bool, K::IsSome(Box::new(a)))), Box::new(got), Box::new(b)));
                wrap(pre, e)
            }
            Kind::Call(f, v, dot) => return self.call(f, v, *dot, pos, want),
            Kind::Dot(a, n) => {
                let a = self.expr(a, None)?;
                return self.dot(a, n, pos);
            }
            Kind::At(a, i) => {
                let a = self.expr(a, None)?;
                if let Type::Tuple(_) = a.ty {
                    return Err(Fail::new(pos, "K030", "a tuple cannot be indexed with [ ]", "its fields can have different types", "t.0, t.1 or let (a, b) = t"));
                }
                let i = self.expr(i, Some(&Type::Int))?;
                let i = self.fit(i, &Type::Int, pos)?;
                match a.ty.clone() {
                    Type::List(t) => E::new(*t, K::At(Box::new(a), Box::new(i), pos)),
                    Type::V2 | Type::V3 => {
                        let n = a.ty.parts();
                        match i.k {
                            K::I(k) if (0..n as i64).contains(&k) => E::new(Type::F32, K::Comp(Box::new(a), k as usize)),
                            K::I(k) => return Err(Fail::new(pos, "K033", format!("there is no field {k}"), format!("{} has fields 0..={}", self.say(&a.ty), n - 1), "correct the number")),
                            _ => E::new(Type::F32, K::CompAt(Box::new(a), Box::new(i), pos)),
                        }
                    }
                    t => return self.wrong(pos, &t, &Type::List(Box::new(Type::F32))),
                }
            }
            Kind::Slice(a, i, j) => {
                let a = self.expr(a, None)?;
                if !matches!(a.ty, Type::List(_)) {
                    return self.wrong(pos, &a.ty, &Type::List(Box::new(Type::F32)));
                }
                let mut end = |e: &Option<Box<Expr>>| -> R<Option<Box<E>>> {
                    let Some(e) = e else { return Ok(None) };
                    let v = self.expr(e, Some(&Type::Int))?;
                    Ok(Some(Box::new(self.fit(v, &Type::Int, e.pos)?)))
                };
                let (i, j) = (end(i)?, end(j)?);
                E::new(a.ty.clone(), K::Slice(Box::new(a), i, j, pos))
            }
            Kind::Tuple(v) => {
                let wants: Vec<Option<Type>> = match want {
                    Some(Type::Tuple(t)) if t.len() == v.len() => t.iter().cloned().map(Some).collect(),
                    _ => vec![None; v.len()],
                };
                let mut out = Vec::new();
                for (e, w) in v.iter().zip(&wants) {
                    let a = self.expr(e, w.as_ref())?;
                    let a = if let Some(w) = w { self.fit(a, w, e.pos)? } else { a };
                    out.push(self.own(a));
                }
                if out.is_empty() {
                    return Ok(E::unit());
                }
                E::new(Type::Tuple(out.iter().map(|e| e.ty.clone()).collect()), K::Tuple(out))
            }
            Kind::List(v) => {
                let elem = match want {
                    Some(Type::List(t)) => Some((**t).clone()),
                    Some(Type::V2 | Type::V3) => Some(Type::F32),
                    _ => None,
                };
                let listed = matches!(want, Some(Type::List(_)));
                let mut out = Vec::new();
                let mut elem = elem;
                if elem.is_none() && v.iter().any(|e| matches!(e.kind, Kind::Float(..))) {
                    elem = Some(Type::F32);
                }
                for e in v {
                    let a = self.expr(e, elem.as_ref())?;
                    let a = match &elem {
                        Some(t) => self.fit(a, t, e.pos)?,
                        None => {
                            elem = Some(a.ty.clone());
                            a
                        }
                    };
                    out.push(self.own(a));
                }
                let Some(elem) = elem else {
                    return Err(Fail::new(pos, "K032", "the type of this empty list is unknown", "nothing before it decides what goes in", "write the type: var xs: [f32] = [];"));
                };
                if !listed && elem == Type::F32 && (out.len() == 2 || out.len() == 3) {
                    E::new(if out.len() == 2 { Type::V2 } else { Type::V3 }, K::Vec(out))
                } else if matches!(want, Some(Type::V2 | Type::V3)) {
                    return Err(Fail::new(pos, "K030", format!("{} needs {} numbers", self.say(want.unwrap()), want.unwrap().parts()), "the count differs", "match the count"));
                } else {
                    E::new(Type::List(Box::new(elem)), K::List(out))
                }
            }
            Kind::Fill(a, n) => {
                let w = match want {
                    Some(Type::List(t)) => Some((**t).clone()),
                    Some(Type::V2 | Type::V3) => Some(Type::F32),
                    _ => None,
                };
                let a = self.expr(a, w.as_ref())?;
                if let (Kind::Int(n @ (2 | 3)), Type::F32, false) = (&n.kind, &a.ty, matches!(want, Some(Type::List(_)))) {
                    let mut pre = Vec::new();
                    let a = self.once(a, &mut pre);
                    return Ok(wrap(pre, E::new(if *n == 2 { Type::V2 } else { Type::V3 }, K::Vec(vec![a; *n as usize]))));
                }
                let n = self.expr(n, Some(&Type::Int))?;
                let n = self.fit(n, &Type::Int, pos)?;
                let a = self.own(a);
                E::new(Type::List(Box::new(a.ty.clone())), K::Fill(Box::new(a), Box::new(n)))
            }
            Kind::Gather(g, l) => return self.gather(*g, l, pos, want),
            Kind::Shape(n, v, base) => {
                let Some(i) = self.c.shape_ix.get(n).copied() else {
                    let all: Vec<String> = self.c.shape_ix.keys().cloned().collect();
                    return Err(Fail::new(pos, "K005", format!("there is no shape named `{n}`"), "only shapes written as value name { field: type } exist", near(n, &all).map_or("write the shape first".into(), |y| format!("did you mean `{y}`?"))));
                };
                let shape = self.c.shapes[i].clone();
                if shape.opaque() {
                    return Err(opaque(pos, n));
                }
                let mut pre = Vec::new();
                for (f, e) in v {
                    if !shape.fields.iter().any(|x| x.0 == *f) {
                        let all: Vec<String> = shape.fields.iter().map(|x| x.0.clone()).collect();
                        return Err(Fail::new(e.pos, "K005", format!("`{n}` has no field `{f}`"), format!("its fields are: {}", all.join(", ")), near(f, &all).map_or("add the field to the shape, or remove it here".into(), |y| format!("did you mean `{y}`?"))));
                    }
                }
                // evaluated in the order written, so that the order of random numbers does not change
                let mut got: HashMap<&str, E> = HashMap::new();
                for (f, e) in v {
                    let t = &shape.fields.iter().find(|x| x.0 == *f).unwrap().1;
                    let a = self.expr(e, Some(t))?;
                    let a = self.fit(a, t, e.pos)?;
                    let a = self.own(a);
                    let a = if a.ty.flat() && !a.place() { self.once(a, &mut pre) } else { a };
                    got.insert(f, a);
                }
                let base = match base {
                    None => None,
                    Some(b) => {
                        let b = self.expr(b, Some(&Type::Shape(i)))?;
                        let b = self.fit(b, &Type::Shape(i), pos)?;
                        Some(self.once(b, &mut pre))
                    }
                };
                let (mut out, mut how) = (Vec::new(), Vec::new());
                for ((f, t), d) in shape.fields.iter().zip(&shape.defaults) {
                    how.push(if got.contains_key(f.as_str()) { From::Given } else if base.is_some() { From::Base } else { From::Default });
                    out.push(match (got.remove(f.as_str()), &base, d) {
                        (Some(e), ..) => e,
                        (None, Some(b), _) => {
                            let k = shape.fields.iter().position(|x| x.0 == *f).unwrap();
                            self.own(E::new(t.clone(), K::Field(Box::new(b.clone()), k)))
                        }
                        (None, None, Some(d)) => {
                            let e = self.expr(d, Some(t))?;
                            self.fit(e, t, d.pos)?
                        }
                        (None, None, None) => return Err(Fail::new(pos, "K034", format!("`{f}` is missing from `{n}`"), format!("`{f}` has no default"), format!("write {f}: {}", self.say(t)))),
                    });
                }
                wrap(pre, E::new(Type::Shape(i), K::Shape(out, how)))
            }
            Kind::If(c, a, b) => {
                let mark = self.scope.len();
                let mut pre = Vec::new();
                let (c, bind) = self.cond(c, &mut pre)?;
                let a_pos = a.last.as_ref().map_or(pos, |e| e.pos);
                // when the left side is None, the type is known from the right
                let mut later = None;
                if let (None, Some(b), Some(Kind::None)) = (want, b, a.last.as_ref().map(|e| &e.kind)) {
                    later = Some(self.block(b, None, None)?.ty);
                }
                let want = want.or(later.as_ref());
                let ea = self.block(a, want, bind)?;
                self.scope.truncate(mark);
                let Some(b) = b else {
                    // an if without a value
                    if !matches!(ea.ty, Type::Unit | Type::Never) {
                        return Err(Fail::new(a_pos, "K031", "an if without else gives a value", "there is no value to give when the condition is false", "add else { .. }, or end it with `;`"));
                    }
                    return Ok(wrap(pre, E::new(Type::Unit, K::If(Box::new(c), Box::new(ea), Box::new(E::unit())))));
                };
                let w = if matches!(ea.ty, Type::Never | Type::Unit) { want.cloned() } else { Some(ea.ty.clone()) };
                let eb = self.block(b, w.as_ref(), None)?;
                let (mut ea, mut eb) = (ea, eb);
                if ea.ty == Type::Int && eb.ty == Type::F32 {
                    ea = self.fit(strip(ea), &Type::F32, a_pos)?;
                }
                let ty = if ea.ty == Type::Never { eb.ty.clone() } else { ea.ty.clone() };
                eb = self.fit(eb, &ty, b.last.as_ref().map_or(pos, |e| e.pos))?;
                if !matches!(ty, Type::Unit | Type::Never) {
                    (ea, eb) = (self.own(ea), self.own(eb));
                }
                wrap(pre, E::new(ty, K::If(Box::new(c), Box::new(ea), Box::new(eb))))
            }
            Kind::Block(b) => return self.block(b, want, None),
            Kind::Mut(_) => return Err(Fail::new(pos, "K035", "`&mut` is only used in calls", "a name cannot refer to another value", "keep the value in a var and pass it with f(&mut x)")),
            Kind::Lambda(..) => return Err(Fail::new(pos, "K035", "a |x| expression cannot be used here", "name it with let f = |x| expr;, or pass it to sort_by", "let f = |x| expr;")),
            Kind::As(a, t) => {
                let t = self.c.ty(t, pos)?;
                let a = self.expr(a, None)?;
                return self.convert(a, &t, pos);
            }
        })
    }
    fn convert(&self, a: E, t: &Type, pos: Pos) -> R<E> {
        Ok(match (&a.ty, t) {
            (x, y) if x == y => a,
            (Type::Int, Type::F32) => match a.k {
                K::I(x) => E::new(Type::F32, K::F(x as f32)),
                _ => E::new(Type::F32, K::Math(Math::F32, vec![a])),
            },
            (Type::F64, Type::F32) => E::new(Type::F32, K::Math(Math::F32, vec![a])),
            (Type::Int | Type::F32, Type::F64) => E::new(Type::F64, K::Math(Math::F64, vec![a])),
            (Type::F32 | Type::F64 | Type::Bool, Type::Int) => E::new(Type::Int, K::Math(Math::Int, vec![a])),
            _ => return self.wrong(pos, &a.ty, t),
        })
    }
    /// Reads the pattern and prepares what it binds
    fn cond(&mut self, c: &Cond, pre: &mut Vec<S>) -> R<(E, Option<(Pat, E, Pos)>)> {
        match c {
            Cond::Yes(e) => {
                let c = self.expr(e, Some(&Type::Bool))?;
                Ok((self.fit(c, &Type::Bool, e.pos)?, None))
            }
            Cond::Some(p, e) => {
                let a = self.expr(e, None)?;
                let Type::Opt(t) = a.ty.clone() else {
                    return Err(Fail::new(e.pos, "K030", format!("{} always has a value", self.say(&a.ty)), "`if let Some(..)` is only for a value that may be missing (T?)", "use a plain let"));
                };
                let a = self.once(a, pre);
                let inner = E::new(*t, K::Unwrap(Box::new(a.clone()), e.pos));
                Ok((E::new(Type::Bool, K::IsSome(Box::new(a))), Some((p.clone(), inner, e.pos))))
            }
        }
    }
    fn name(&mut self, n: &str, pos: Pos, want: Option<&Type>) -> R<E> {
        match self.find(n) {
            Some(Bind::Local(i, _)) => return Ok(E::local(&self.locals[i].ty.clone(), i)),
            Some(Bind::Lambda(_)) => return Err(Fail::new(pos, "K035", format!("`{n}` is a |x| expression and cannot be used as a value"), "it can only be called", format!("call it: {n}(..)"))),
            None => {}
        }
        let f = |x: f32| Ok(E::new(Type::F32, K::F(x)));
        match n {
            "PI" => return f(std::f32::consts::PI),
            "TAU" => return f(std::f32::consts::TAU),
            "FRAC_PI_2" => return f(std::f32::consts::FRAC_PI_2),
            "SQRT_2" => return f(std::f32::consts::SQRT_2),
            "MAX" => return f(f32::MAX),
            "MIN" => return f(f32::MIN),
            "INFINITY" => return f(f32::INFINITY),
            _ => {}
        }
        if let Some(k) = self.c.index.get(n).copied() {
            let s = &self.c.sigs[k];
            if let Some(e) = &s.constant {
                let t = s.ret.clone();
                let e = self.expr(&e.clone(), Some(&t))?;
                return self.fit(e, &t, pos);
            }
            if s.params.is_empty() {
                if let Some(r) = &self.reads {
                    if !r.iter().any(|x| x == n) {
                        let have = if r.is_empty() { format!("reads {n};") } else { format!("reads {}, {n};", r.join(", ")) };
                        return Err(Fail::new(pos, "K022", format!("`{}` reads the value `{n}` without declaring it", self.name), format!("without `{n}` in reads, a change to it would not trigger recomputing"), have));
                    }
                }
                return Ok(E::new(s.ret.clone(), K::Call(k, Vec::new())));
            }
            return Err(Fail::new(pos, "K036", format!("`{n}` takes parameters"), "it is named but not called", format!("call it: {n}(..)")));
        }
        let _ = want;
        self.unknown(n, pos, false)
    }
    fn dot(&mut self, a: E, n: &str, pos: Pos) -> R<E> {
        match a.ty.clone() {
            Type::Shape(i) => {
                let s = &self.c.shapes[i];
                if s.opaque() {
                    return Err(opaque(pos, &s.name));
                }
                match s.fields.iter().position(|f| f.0 == n) {
                    Some(k) => Ok(E::new(s.fields[k].1.clone(), K::Field(Box::new(a), k))),
                    None => {
                        let all: Vec<String> = s.fields.iter().map(|f| f.0.clone()).collect();
                        Err(Fail::new(pos, "K005", format!("`{}` has no field `{n}`", s.name), format!("its fields are: {}", all.join(", ")), near(n, &all).map_or("add the field to the shape".into(), |y| format!("did you mean `{y}`?"))))
                    }
                }
            }
            Type::V2 | Type::V3 => match VECS.iter().position(|v| *v == n).filter(|k| *k < a.ty.parts()) {
                Some(k) => Ok(E::new(Type::F32, K::Comp(Box::new(a), k))),
                None => Err(Fail::new(pos, "K005", format!("{} has no field `{n}`", self.say(&a.ty)), "the fields of v2 and v3 are x, y, z or [0], [1], [2]", "correct the field name")),
            },
            Type::Tuple(t) => match n.parse::<usize>() {
                Ok(k) if k < t.len() => Ok(E::new(t[k].clone(), K::Field(Box::new(a), k))),
                _ => Err(Fail::new(pos, "K005", format!("the tuple has no field `{n}`"), format!("its fields are 0..={}", t.len() - 1), "correct the number")),
            },
            Type::Opt(t) if matches!(*t, Type::Shape(_)) => Err(Fail::new(pos, "K030", format!("{} may be missing, so its fields cannot be read directly", self.say(&a.ty)), "check first that there is a value", "if let Some(v) = x { v.field } or unwrap(x).field")),
            t => Err(Fail::new(pos, "K005", format!("{} has no fields", self.say(&t)), "only shapes, v2, v3 and tuples have fields", format!("if this was meant as a call, write .{n}()"))),
        }
    }
    fn bin(&mut self, op: Op, a: &Expr, b: &Expr, pos: Pos, want: Option<&Type>) -> R<E> {
        if matches!(op, Op::And | Op::Or) {
            let ea = self.expr(a, Some(&Type::Bool))?;
            let ea = self.fit(ea, &Type::Bool, a.pos)?;
            let eb = self.expr(b, Some(&Type::Bool))?;
            let eb = self.fit(eb, &Type::Bool, b.pos)?;
            return Ok(E::new(Type::Bool, K::Bin(op, Box::new(ea), Box::new(eb), pos)));
        }
        let compare = matches!(op, Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne);
        // an integer literal becomes f32 if the other side is f32. None follows the other side too
        let lit = |e: &Expr| matches!(e.kind, Kind::Int(_) | Kind::None);
        let hint = if compare { None } else { want.filter(|t| matches!(t, Type::V2 | Type::V3 | Type::F32)) };
        let vec_lit = |e: &Expr| matches!(e.kind, Kind::List(_));
        let (mut ea, mut eb);
        if lit(a) && !lit(b) {
            eb = self.expr(b, None)?;
            ea = self.expr(a, Some(if matches!(eb.ty, Type::Int | Type::F64 | Type::Opt(_)) { &eb.ty } else { &Type::F32 }))?;
        } else {
            ea = self.expr(a, if vec_lit(a) { hint } else { None })?;
            let w = if lit(b) && matches!(ea.ty, Type::V2 | Type::V3) { Type::F32 } else { ea.ty.clone() };
            eb = self.expr(b, (lit(b) || vec_lit(b) || matches!(b.kind, Kind::Call(..))).then_some(&w))?;
        }
        // a decimal literal is read as f64 if the other side is f64
        if ea.ty == Type::F64 && eb.ty != Type::F64 && literal(b) {
            eb = self.expr(b, Some(&Type::F64))?;
        } else if eb.ty == Type::F64 && ea.ty != Type::F64 && literal(a) {
            ea = self.expr(a, Some(&Type::F64))?;
        }
        if ea.ty == Type::F32 && matches!(eb.k, K::I(_)) {
            eb = self.fit(eb, &Type::F32, b.pos)?;
        }
        if eb.ty == Type::F32 && matches!(ea.k, K::I(_)) {
            ea = self.fit(ea, &Type::F32, a.pos)?;
        }
        let num = |t: &Type| matches!(t, Type::Int | Type::F32 | Type::F64 | Type::V2 | Type::V3);
        let ty = if compare {
            let ordered = matches!(op, Op::Lt | Op::Le | Op::Gt | Op::Ge);
            if ea.ty != eb.ty {
                let (t, p, w) = if ea.ty == Type::Int { (&ea.ty, a.pos, &eb.ty) } else { (&eb.ty, b.pos, &ea.ty) };
                return self.wrong(p, t, w);
            }
            if ordered && !matches!(ea.ty, Type::Int | Type::F32 | Type::F64) {
                return Err(Fail::new(pos, "K030", format!("{} cannot be ordered", self.say(&ea.ty)), "only int, f32 and f64 can be compared this way", "to compare lengths, use length(v)"));
            }
            if ea.ty.outside(&self.c.shapes, 0) {
                return Err(opaque(pos, &self.say(&ea.ty)));
            }
            Type::Bool
        } else {
            match (&ea.ty, &eb.ty) {
                (Type::F64, Type::F64) if op == Op::Rem => return self.wrong(pos, &Type::F64, &Type::F32),
                (x, y) if x == y && num(x) => x.clone(),
                (v @ (Type::V2 | Type::V3), Type::F32) if matches!(op, Op::Mul | Op::Div) => v.clone(),
                (Type::F32, v @ (Type::V2 | Type::V3)) if op == Op::Mul => v.clone(),
                (Type::Int, y) if num(y) => return self.wrong(a.pos, &Type::Int, y),
                (x, Type::Int) if num(x) => return self.wrong(b.pos, &Type::Int, &if *x == Type::F32 { Type::F32 } else { x.clone() }),
                (x, y) => {
                    return Err(Fail::new(pos, "K030", format!("{} and {} cannot be combined like this", self.say(x), self.say(y)), "both sides must have the same type, or a vector is multiplied or divided by a number", "convert one side"));
                }
            }
        };
        Ok(E::new(ty, K::Bin(op, Box::new(ea), Box::new(eb), pos)))
    }
    fn bind(&mut self, p: &Pat, var: bool, e: E, pos: Pos, out: &mut Vec<S>) -> R<()> {
        match p {
            Pat::Name(n) => {
                let id = self.local(n, e.ty.clone());
                let e = if e.place() && !e.ty.flat() && !var && !self.can_change(&e) {
                    self.locals[id].alias = Some(false);
                    e
                } else {
                    self.own(e)
                };
                out.push(S::Let(id, e));
                self.scope.push((n.clone(), Bind::Local(id, var)));
            }
            Pat::Tuple(v) => {
                let parts: Vec<E> = match &e.ty {
                    Type::Tuple(t) if t.len() == v.len() => {
                        let t = t.clone();
                        let e = self.once(e, out);
                        t.into_iter().enumerate().map(|(k, t)| E::new(t, K::Field(Box::new(e.clone()), k))).collect()
                    }
                    t if matches!(t, Type::V2 | Type::V3) && t.parts() == v.len() => {
                        let e = self.once(e, out);
                        (0..v.len()).map(|k| E::new(Type::F32, K::Comp(Box::new(e.clone()), k))).collect()
                    }
                    t => return Err(Fail::new(pos, "K030", format!("{} names cannot take apart {}", v.len(), self.say(t)), "the tuple must have as many fields as there are names", "match the number of names")),
                };
                for (p, e) in v.iter().zip(parts) {
                    self.bind(p, var, e, pos, out)?;
                }
            }
        }
        Ok(())
    }
    fn block(&mut self, b: &Block, want: Option<&Type>, bind: Option<(Pat, E, Pos)>) -> R<E> {
        let mark = self.scope.len();
        let mut out = Vec::new();
        if let Some((p, e, pos)) = bind {
            self.bind(&p, false, e, pos, &mut out)?;
        }
        let mut never = false;
        for s in &b.stmts {
            never |= self.stmt(s, &mut out)?;
        }
        let last = match &b.last {
            Some(e) => {
                let e = self.expr(e, want)?;
                // places of values made inside are gone when the body ends
                let e = if matches!(e.ty, Type::Unit) {
                    out.push(S::Expr(e));
                    None
                } else {
                    Some(Box::new(self.own(e)))
                };
                e
            }
            None => None,
        };
        self.scope.truncate(mark);
        let ty = last.as_ref().map_or(if never { Type::Never } else { Type::Unit }, |e| if never { Type::Never } else { e.ty.clone() });
        if out.is_empty() {
            if let Some(e) = last {
                return Ok(*e);
            }
        }
        Ok(E::new(ty, K::Block(None, out, last)))
    }
    /// Whether control never goes past this line
    fn stmt(&mut self, s: &Stmt, out: &mut Vec<S>) -> R<bool> {
        let pos = s.pos;
        match &s.kind {
            Do::Let(p, var, t, e) => {
                if let (Kind::Lambda(v, body), Pat::Name(n)) = (&e.kind, p) {
                    let l = Lambda { params: v.iter().map(|n| Param { name: n.clone(), ty: Ty::Name("any".into()), inout: false }).collect(), typed: false, ret: None, body: (**body).clone(), scope: self.scope.clone() };
                    self.scope.push((n.clone(), Bind::Lambda(Rc::new(l))));
                    return Ok(false);
                }
                let t = t.as_ref().map(|t| self.c.ty(t, pos)).transpose()?;
                let mut v = self.expr(e, t.as_ref())?;
                if let Some(t) = &t {
                    v = self.fit(v, t, e.pos)?;
                }
                if v.ty == Type::Unit {
                    return Err(Fail::new(e.pos, "K031", "a name is given to something that has no value", "this expression gives nothing", "remove the let and keep the expression"));
                }
                let never = v.ty == Type::Never;
                if never {
                    out.push(S::Expr(v));
                    return Ok(true);
                }
                self.bind(p, *var, v, pos, out)?;
            }
            Do::LetSome(p, e, b) => {
                let (c, bind) = self.cond(&Cond::Some(p.clone(), e.clone()), out)?;
                let b2 = self.block(b, None, None)?;
                if b2.ty != Type::Never {
                    return Err(Fail::new(pos, "K031", "`else` runs through to its end", "without a value the rest cannot continue", "end the else with continue, break or return"));
                }
                out.push(S::Expr(E::new(Type::Unit, K::If(Box::new(c), Box::new(E::unit()), Box::new(b2)))));
                let (p, e, pos) = bind.unwrap();
                self.bind(&p, false, e, pos, out)?;
            }
            Do::Set(p, op, v) => {
                let place = self.expr(p, None)?;
                if !place.place() {
                    return Err(Fail::new(pos, "K037", "this cannot be assigned to", "the left side must be a var or a part of one", "make it first with var x = .."));
                }
                if !self.can_change(&place) {
                    let n = place.root().map_or(String::new(), |r| self.locals[r].name.clone());
                    return Err(Fail::new(pos, "K037", format!("`{n}` cannot be changed"), "a let and a plain parameter never change", format!("make it with var {n} = .., or take the parameter as {n}: &mut T. For list items: for mut x in xs")));
                }
                let e = match op {
                    None => self.expr(v, Some(&place.ty.clone()))?,
                    Some(op) => {
                        let v2 = self.expr(v, Some(if matches!(op, Op::Mul | Op::Div) && matches!(place.ty, Type::V2 | Type::V3) { &Type::F32 } else { &place.ty }))?;
                        if v2.ty == Type::Int && place.ty != Type::Int {
                            return self.wrong(v.pos, &v2.ty, &Type::F32);
                        }
                        let ok = v2.ty == place.ty || (v2.ty == Type::F32 && matches!(place.ty, Type::V2 | Type::V3) && matches!(op, Op::Mul | Op::Div));
                        if !ok {
                            return self.wrong(v.pos, &v2.ty, &place.ty);
                        }
                        E::new(place.ty.clone(), K::Bin(*op, Box::new(place.clone()), Box::new(v2), pos))
                    }
                };
                let e = self.fit(e, &place.ty, v.pos)?;
                let e = self.own(e);
                out.push(S::Set(place, e));
            }
            Do::For(l) => {
                let mut body = Vec::new();
                self.looped(l, pos, out, &mut body, |f, body| {
                    let b = f.block(&l.body, None, None)?;
                    body.push(S::Expr(b));
                    Ok(())
                })?;
            }
            Do::While(c, b) => {
                let endless = matches!(c, Cond::Yes(Expr { kind: Kind::Bool(true), .. }));
                let mut pre = Vec::new();
                let (c, bind) = self.cond(c, &mut pre)?;
                let mark = self.scope.len();
                let body = self.block(b, None, bind)?;
                self.scope.truncate(mark);
                if pre.is_empty() {
                    out.push(S::While(c, vec![S::Expr(body)]));
                } else {
                    let mut v = pre;
                    v.push(S::Expr(E::new(Type::Unit, K::If(Box::new(c), Box::new(E::unit()), Box::new(E::new(Type::Never, K::Block(None, vec![S::Break], None)))))));
                    v.push(S::Expr(body));
                    out.push(S::While(E::new(Type::Bool, K::B(true)), v));
                }
                let _ = endless;
            }
            Do::Break => {
                out.push(S::Break);
                return Ok(true);
            }
            Do::Continue => {
                out.push(S::Continue);
                return Ok(true);
            }
            Do::Return(e) => {
                let exit = self.exits.last().cloned();
                let want = exit.as_ref().map_or(Some(self.ret.clone()), |x| x.1.clone());
                let v = match e {
                    None => None,
                    Some(e) => {
                        let v = self.expr(e, want.as_ref())?;
                        let v = match &want {
                            Some(w) => self.fit(v, w, e.pos)?,
                            None => v,
                        };
                        Some(self.own(v))
                    }
                };
                match exit {
                    None => {
                        if v.is_none() && self.ret != Type::Unit {
                            return Err(Fail::new(pos, "K031", "return has no value", format!("`{}` must give {}", self.name, self.say(&self.ret)), "return value;"));
                        }
                        out.push(S::Return(v));
                    }
                    Some((l, t)) => {
                        if t.is_none() {
                            let n = self.exits.len();
                            self.exits[n - 1].1 = Some(v.as_ref().map_or(Type::Unit, |v| v.ty.clone()));
                        }
                        out.push(S::Leave(l, v));
                    }
                }
                return Ok(true);
            }
            Do::Must(e, say) => {
                let c = self.expr(e, Some(&Type::Bool))?;
                let c = self.fit(c, &Type::Bool, e.pos)?;
                let mut show = Vec::new();
                self.shown(&c, &mut show);
                for (n, b) in self.scope.iter().rev() {
                    if let Bind::Local(i, _) = b {
                        if show.len() < 14 && self.locals[*i].ty.flat() && !show.iter().any(|s: &(String, E)| s.0 == *n) {
                            show.push((n.clone(), E::local(&self.locals[*i].ty, *i)));
                        }
                    }
                }
                out.push(S::Must(c, show, pos, say.clone()));
            }
            Do::Expr(e) => {
                let v = self.expr(e, None)?;
                let never = v.ty == Type::Never;
                out.push(S::Expr(v));
                return Ok(never);
            }
        }
        Ok(false)
    }
    /// Both sides of a failed condition. Only those that give the same value when computed again
    fn shown(&self, c: &E, out: &mut Vec<(String, E)>) {
        fn pure(e: &E) -> bool {
            match &e.k {
                K::F(_) | K::D(_) | K::I(_) | K::B(_) | K::S(_) | K::Local(_) => true,
                K::Field(a, _) | K::Comp(a, _) | K::Neg(a) | K::Not(a) | K::Len(a) | K::Unwrap(a, _) => pure(a),
                K::At(a, b, _) | K::CompAt(a, b, _) | K::Bin(_, a, b, _) => pure(a) && pure(b),
                K::Math(_, v) | K::Vec(v) => v.iter().all(pure),
                _ => false,
            }
        }
        if let K::Bin(op, a, b, _) = &c.k {
            if matches!(op, Op::And | Op::Or) {
                self.shown(a, out);
                self.shown(b, out);
            } else if a.ty.flat() && pure(a) && pure(b) {
                for (n, e) in [("left", a), ("right", b)] {
                    if !matches!(e.k, K::F(_) | K::I(_) | K::Local(_) | K::S(_)) {
                        out.push((n.into(), (**e).clone()));
                    }
                }
            }
        }
    }
    fn looped(&mut self, l: &Loop, pos: Pos, out: &mut Vec<S>, body: &mut Vec<S>, fill: impl FnOnce(&mut Self, &mut Vec<S>) -> R<()>) -> R<()> {
        let mark = self.scope.len();
        let i = self.local("i", Type::Int);
        let at = E::local(&Type::Int, i);
        let (a, b);
        match &l.over {
            Over::Range(x, y, closed) => {
                let fa = self.expr(x, Some(&Type::Int))?;
                a = self.fit(fa, &Type::Int, x.pos)?;
                let e = self.expr(y, Some(&Type::Int))?;
                let e = self.fit(e, &Type::Int, y.pos)?;
                b = if *closed { E::new(Type::Int, K::Bin(Op::Add, Box::new(e), Box::new(E::new(Type::Int, K::I(1))), pos)) } else { e };
                let Pat::Name(n) = &l.pat else {
                    return Err(Fail::new(pos, "K030", "a range takes one name", "it gives one number at a time", "for i in a..b"));
                };
                self.locals[i].name.clone_from(n);
                self.scope.push((n.clone(), Bind::Local(i, false)));
            }
            Over::List(x) => {
                a = E::new(Type::Int, K::I(0));
                let (kind, lists): (&str, &[Expr]) = match &x.kind {
                    Kind::Call(f, v, _) if f == "enumerate" && v.len() == 1 => ("enumerate", v),
                    Kind::Call(f, v, _) if f == "zip" && v.len() == 2 => ("zip", v),
                    _ => ("", std::slice::from_ref(x)),
                };
                let mut got = Vec::new();
                for x in lists {
                    let e = self.expr(x, None)?;
                    if !matches!(e.ty, Type::List(_)) {
                        let mut w = Fail::new(x.pos, "K030", format!("{} cannot be looped over", self.say(&e.ty)), "for goes over a range or a list", "for i in 0..n or for x in xs");
                        if e.ty == Type::Int {
                            w.fix = "for i in 0..n".into();
                        }
                        return Err(w);
                    }
                    got.push(self.once(e, out));
                }
                let n = got.iter().map(|e| E::new(Type::Int, K::Len(Box::new(e.clone())))).reduce(|a, b| E::new(Type::Int, K::Math(Math::IntMin, vec![a, b]))).unwrap();
                b = n;
                let items: Vec<E> = got.iter().map(|e| {
                    let Type::List(t) = &e.ty else { unreachable!() };
                    E::new((**t).clone(), K::At(Box::new(e.clone()), Box::new(at.clone()), pos))
                }).collect();
                if l.inout {
                    let Pat::Name(n) = &l.pat else {
                        return Err(Fail::new(pos, "K030", "a loop that changes items takes one name", "only for mut x in xs is allowed", "loop over indices and change xs[i]"));
                    };
                    let item = items.into_iter().next().unwrap();
                    if !self.can_change(&item) {
                        let r = item.root().map_or(String::new(), |r| self.locals[r].name.clone());
                        return Err(Fail::new(pos, "K037", format!("`{r}` cannot be changed"), "to change items in a loop, the list must be a var", format!("make it with var {r} = ..")));
                    }
                    let id = self.local(n, item.ty.clone());
                    self.locals[id].alias = Some(true);
                    self.locals[id].addressed = true;
                    body.push(S::Let(id, item));
                    self.scope.push((n.clone(), Bind::Local(id, true)));
                } else {
                    let mut parts = items;
                    if kind == "enumerate" {
                        parts.insert(0, at.clone());
                    }
                    if parts.len() == 1 {
                        let e = parts.pop().unwrap();
                        self.bind(&l.pat, false, e, pos, body)?;
                    } else {
                        let Pat::Tuple(v) = &l.pat else {
                            return Err(Fail::new(pos, "K030", format!("{kind} takes two names"), "it gives two values together", "for (a, b) in .."));
                        };
                        if v.len() != 2 {
                            return Err(Fail::new(pos, "K030", format!("{kind} takes two names"), "it gives two values together", "for (a, b) in .."));
                        }
                        for (p, e) in v.iter().zip(parts) {
                            self.bind(p, false, e, pos, body)?;
                        }
                    }
                }
            }
        }
        fill(self, body)?;
        self.scope.truncate(mark);
        out.push(S::Range(i, a, b, std::mem::take(body)));
        Ok(())
    }
    fn gather(&mut self, g: Gather, l: &Loop, pos: Pos, want: Option<&Type>) -> R<E> {
        let mut out = Vec::new();
        let mut body = Vec::new();
        let elem = match g {
            Gather::List => match want {
                Some(Type::List(t)) => Some((**t).clone()),
                _ => None,
            },
            Gather::Any | Gather::All | Gather::Count => Some(Type::Bool),
            Gather::Min | Gather::Max => Some(want.filter(|t| matches!(t, Type::Int | Type::F64)).cloned().unwrap_or(Type::F32)),
            Gather::Sum => want.cloned(),
            Gather::First => match want {
                Some(Type::Opt(t)) => Some((**t).clone()),
                _ => None,
            },
        };
        let acc = self.local("acc", Type::Unit);
        self.looped(l, pos, &mut out, &mut body, |f, body| {
            // the body of this for gives a value
            let v = f.block(&l.body, elem.as_ref(), None)?;
            let vpos = l.body.last.as_ref().map_or(pos, |e| e.pos);
            if matches!(v.ty, Type::Unit | Type::Never) {
                return Err(Fail::new(pos, "K031", "the body of a gathering for gives no value", "it must give one value each time round. Use continue to skip", "end the body with a value and no `;`"));
            }
            let v = match (&elem, g) {
                (Some(t), Gather::Any | Gather::All | Gather::Count | Gather::List | Gather::First) => f.fit(v, t, vpos)?,
                _ => v,
            };
            let num = match g {
                Gather::Sum => matches!(v.ty, Type::Int | Type::F32 | Type::F64 | Type::V2 | Type::V3),
                Gather::Min | Gather::Max => matches!(v.ty, Type::Int | Type::F32 | Type::F64),
                _ => true,
            };
            if !num {
                return f.wrong(vpos, &v.ty, &Type::F32);
            }
            let vt = v.ty.clone();
            let ty = match g {
                Gather::List => Type::List(Box::new(vt.clone())),
                Gather::Any | Gather::All => Type::Bool,
                Gather::Count => Type::Int,
                Gather::First => Type::Opt(Box::new(vt.clone())),
                _ => vt.clone(),
            };
            f.locals[acc].ty = ty.clone();
            let a = E::local(&ty, acc);
            let set = |v: E| S::Set(a.clone(), v);
            let int = vt == Type::Int;
            match g {
                Gather::List => body.push(S::Expr(E::new(Type::Unit, K::Push(Box::new(a.clone()), Box::new(f.own(v)))))),
                Gather::Any | Gather::All => {
                    let hit = if g == Gather::Any { v } else { E::new(Type::Bool, K::Not(Box::new(v))) };
                    let stop = E::new(Type::Never, K::Block(None, vec![set(E::new(Type::Bool, K::B(g == Gather::Any))), S::Break], None));
                    body.push(S::Expr(E::new(Type::Unit, K::If(Box::new(hit), Box::new(stop), Box::new(E::unit())))));
                }
                Gather::Count => {
                    let more = E::new(Type::Unit, K::Block(None, vec![set(E::new(Type::Int, K::Bin(Op::Add, Box::new(a.clone()), Box::new(E::new(Type::Int, K::I(1))), pos)))], None));
                    body.push(S::Expr(E::new(Type::Unit, K::If(Box::new(v), Box::new(more), Box::new(E::unit())))));
                }
                Gather::Sum => body.push(set(E::new(vt, K::Bin(Op::Add, Box::new(a.clone()), Box::new(v), pos)))),
                Gather::Min | Gather::Max => {
                    let m = match (g, int) {
                        (Gather::Min, false) => Math::Min,
                        (Gather::Max, false) => Math::Max,
                        (Gather::Min, true) => Math::IntMin,
                        _ => Math::IntMax,
                    };
                    body.push(set(E::new(vt, K::Math(m, vec![a.clone(), v]))));
                }
                Gather::First => {
                    let v = f.own(v);
                    body.push(set(E::new(ty.clone(), K::Some(Box::new(v)))));
                    body.push(S::Break);
                }
            }
            Ok(())
        })?;
        let ty = self.locals[acc].ty.clone();
        let start = match (g, &ty) {
            (Gather::List, _) => K::List(Vec::new()),
            (Gather::Any, _) => K::B(false),
            (Gather::All, _) => K::B(true),
            (Gather::First, _) => K::None,
            (Gather::Min, Type::Int) => K::I(i64::MAX),
            (Gather::Max, Type::Int) => K::I(i64::MIN),
            (Gather::Min, Type::F64) => K::D(f64::MAX),
            (Gather::Max, Type::F64) => K::D(f64::MIN),
            (Gather::Min, _) => K::F(f32::MAX),
            (Gather::Max, _) => K::F(f32::MIN),
            (_, Type::Int) => K::I(0),
            (_, Type::F32) => K::F(0.0),
            (_, Type::F64) => K::D(0.0),
            (_, t) => K::Vec(vec![E::new(Type::F32, K::F(0.0)); t.parts()]),
        };
        let mut all = vec![S::Let(acc, E::new(ty.clone(), start))];
        all.extend(out);
        Ok(E::new(ty.clone(), K::Block(None, all, Some(Box::new(E::local(&ty, acc))))))
    }
    /// Inlines the body at the call
    fn inline(&mut self, l: &Rc<Lambda>, name: &str, args: &[Expr], pos: Pos) -> R<E> {
        if args.len() != l.params.len() {
            return Err(Fail::new(pos, "K036", format!("`{name}` is given {} argument(s)", args.len()), format!("it takes {}: {}", l.params.len(), l.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(", ")), "match the count"));
        }
        if self.depth > 24 {
            return Err(Fail::new(pos, "K038", format!("`{name}` calls itself"), "|x| expressions and small values are inlined where they are called, so they cannot recurse", "use a loop"));
        }
        let mut out = Vec::new();
        let mut inner = l.scope.clone();
        for (p, a) in l.params.iter().zip(args) {
            let t = if l.typed && p.ty != Ty::Name("any".into()) { Some(self.c.ty(&p.ty, pos)?) } else { None };
            // a |x| expression can change an argument if the caller writes &mut
            if p.inout || (!l.typed && matches!(a.kind, Kind::Mut(_))) {
                let e = self.lend(a, t.as_ref())?;
                if let K::Local(i) = e.k {
                    inner.push((p.name.clone(), Bind::Local(i, true)));
                    continue;
                }
                let id = self.local(&p.name, e.ty.clone());
                self.locals[id].alias = Some(true);
                self.locals[id].addressed = true;
                out.push(S::Let(id, e));
                inner.push((p.name.clone(), Bind::Local(id, true)));
                continue;
            }
            if let Kind::Lambda(v, body) = &a.kind {
                let l = Lambda { params: v.iter().map(|n| Param { name: n.clone(), ty: Ty::Name("any".into()), inout: false }).collect(), typed: false, ret: None, body: (**body).clone(), scope: self.scope.clone() };
                inner.push((p.name.clone(), Bind::Lambda(Rc::new(l))));
                continue;
            }
            // a named |x| expression can be passed on too: this is how a tactic is plugged into an expression
            if let Kind::Name(n) = &a.kind {
                if let Some(Bind::Lambda(l)) = self.find(n) {
                    inner.push((p.name.clone(), Bind::Lambda(l)));
                    continue;
                }
            }
            let e = self.expr(a, t.as_ref())?;
            let e = if let Some(t) = &t { self.fit(e, t, a.pos)? } else { e };
            if let K::Local(i) = e.k {
                if !self.can_change(&e) {
                    inner.push((p.name.clone(), Bind::Local(i, false)));
                    continue;
                }
            }
            let id = self.local(&p.name, e.ty.clone());
            // outer values do not change while the body runs, so they are referred to directly
            if e.place() && !e.ty.flat() {
                self.locals[id].alias = Some(false);
            }
            out.push(S::Let(id, e));
            inner.push((p.name.clone(), Bind::Local(id, false)));
        }
        let outer = std::mem::replace(&mut self.scope, inner);
        let label = self.labels;
        self.labels += 1;
        self.exits.push((label, l.ret.clone()));
        self.depth += 1;
        let v = self.expr(&l.body, l.ret.as_ref());
        self.depth -= 1;
        let (_, left) = self.exits.pop().unwrap();
        self.scope = outer;
        let mut v = v?;
        let ret = l.ret.clone().or(left.clone());
        if let Some(t) = &ret {
            if v.ty != Type::Never && *t != Type::Unit {
                v = self.fit(v, t, l.body.pos)?;
            }
        }
        let used = left.is_some() && leaves(&v, label);
        let ty = if v.ty == Type::Never { ret.unwrap_or(Type::Never) } else { v.ty.clone() };
        if !used && out.is_empty() {
            return Ok(v);
        }
        let v = self.own(v);
        if ty == Type::Unit || v.ty == Type::Never {
            out.push(S::Expr(v));
            return Ok(E::new(ty, K::Block(used.then_some(label), out, None)));
        }
        Ok(E::new(ty, K::Block(used.then_some(label), out, Some(Box::new(v)))))
    }
    /// The place to pass as `&mut x`
    fn lend(&mut self, a: &Expr, t: Option<&Type>) -> R<E> {
        let inner = if let Kind::Mut(x) = &a.kind { x } else { a };
        let e = self.expr(inner, None)?;
        if !e.place() {
            return Err(Fail::new(a.pos, "K037", "this is not something that can be changed", "this parameter changes the caller's value", "make it with var x = .. and pass &mut x"));
        }
        if !self.can_change(&e) {
            let n = e.root().map_or(String::new(), |r| self.locals[r].name.clone());
            return Err(Fail::new(a.pos, "K037", format!("`{n}` cannot be changed"), "a let and a plain parameter never change", format!("make it with var {n} = .., or take the parameter as {n}: &mut T")));
        }
        if let Some(t) = t {
            if e.ty != *t {
                return self.wrong(a.pos, &e.ty, t);
            }
        }
        if let Some(r) = e.root() {
            self.locals[r].addressed = true;
        }
        Ok(e)
    }
    fn call(&mut self, f: &str, args: &[Expr], dot: bool, pos: Pos, want: Option<&Type>) -> R<E> {
        if let Some(b) = self.find(f) {
            if let Bind::Lambda(l) = b {
                return self.inline(&l, f, args, pos);
            }
            if !dot {
                return Err(Fail::new(pos, "K036", format!("`{f}` cannot be called"), format!("`{f}` is a value of type {}", if let Bind::Local(i, _) = b { self.say(&self.locals[i].ty.clone()) } else { String::new() }), "if the names clash, rename the value"));
            }
        }
        // `x.truth(..)` calls one particular way
        if let (true, Some(Kind::Name(v))) = (dot, args.first().map(|a| &a.kind)) {
            if self.find(v).is_none() {
                if let Some(k) = self.c.index.get(&format!("{v}.{f}")).copied() {
                    return self.invoke(k, &format!("{v}.{f}"), &args[1..], pos);
                }
            }
        }
        if let Some(k) = self.c.index.get(f).copied() {
            if let Some(l) = self.c.sigs[k].inline.clone() {
                return self.inline(&l, f, args, pos);
            }
            return self.invoke(k, f, args, pos);
        }
        self.builtin(f, args, pos, want)
    }
    fn invoke(&mut self, k: usize, f: &str, args: &[Expr], pos: Pos) -> R<E> {
        let (params, ret) = (self.c.sigs[k].params.clone(), self.c.sigs[k].ret.clone());
        if args.len() != params.len() {
            let say: Vec<String> = params.iter().map(|p| format!("{}{}", if p.1 { "&mut " } else { "" }, self.say(&p.0))).collect();
            return Err(Fail::new(pos, "K036", format!("`{f}` is given {} argument(s)", args.len()), format!("it takes {}: {}", params.len(), say.join(", ")), "match the count"));
        }
        let mut v = Vec::new();
        for (a, (t, inout)) in args.iter().zip(&params) {
            v.push(if *inout {
                let e = self.lend(a, Some(t))?;
                E::new(t.clone(), K::Mut(Box::new(e)))
            } else {
                if let Kind::Mut(_) = &a.kind {
                    return Err(Fail::new(a.pos, "K037", format!("`{f}` does not change this argument"), "the parameter is not declared &mut", "remove &mut, or declare the parameter as x: &mut T"));
                }
                let e = self.expr(a, Some(t))?;
                self.fit(e, t, a.pos)?
            });
        }
        Ok(E::new(ret, K::Call(k, v)))
    }
    fn builtin(&mut self, f: &str, args: &[Expr], pos: Pos, want: Option<&Type>) -> R<E> {
        let one = |k: Math| Some((k, 1));
        let math = match f {
            "sin" => one(Math::Sin),
            "cos" => one(Math::Cos),
            "tan" => one(Math::Tan),
            "asin" => one(Math::Asin),
            "acos" => one(Math::Acos),
            "atan" => one(Math::Atan),
            "exp" => one(Math::Exp),
            "ln" => one(Math::Ln),
            "sqrt" => one(Math::Sqrt),
            "floor" => one(Math::Floor),
            "ceil" => one(Math::Ceil),
            "round" => one(Math::Round),
            "trunc" => one(Math::Trunc),
            "signum" => one(Math::Signum),
            "fract" => one(Math::Fract),
            "atan2" => Some((Math::Atan2, 2)),
            "powf" => Some((Math::Powf, 2)),
            "hypot" => Some((Math::Hypot, 2)),
            _ => None,
        };
        let count = |n: usize| -> R<()> {
            if args.len() == n {
                return Ok(());
            }
            Err(Fail::new(pos, "K036", format!("`{f}` is given {} argument(s)", args.len()), format!("it takes {n}"), "match the count"))
        };
        if let Some((m, n)) = math {
            count(n)?;
            // if the first one is f64, all are f64
            let mut t = want.filter(|t| **t == Type::F64).cloned().unwrap_or(Type::F32);
            let mut v = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let e = self.expr(a, Some(&t))?;
                if i == 0 {
                    t = if e.ty == Type::F64 && !matches!(m, Math::Signum | Math::Fract) { Type::F64 } else { Type::F32 };
                }
                v.push(self.fit(e, &t, a.pos)?);
            }
            return Ok(E::new(t, K::Math(m, v)));
        }
        let int = |k| E::new(Type::Int, k);
        Ok(match f {
            "f32" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                return self.convert(a, &Type::F32, pos);
            }
            "f64" => {
                count(1)?;
                let a = self.expr(&args[0], if literal(&args[0]) { Some(&Type::F64) } else { None })?;
                return self.convert(a, &Type::F64, pos);
            }
            "int" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                return self.convert(a, &Type::Int, pos);
            }
            "is_finite" => {
                count(1)?;
                let a = self.expr(&args[0], Some(&Type::F32))?;
                if matches!(a.ty, Type::V2 | Type::V3) {
                    let mut pre = Vec::new();
                    let a = self.once(a, &mut pre);
                    let e = (0..a.ty.parts()).map(|k| E::new(Type::Bool, K::Math(Math::Finite, vec![E::new(Type::F32, K::Comp(Box::new(a.clone()), k))]))).reduce(|x, y| E::new(Type::Bool, K::Bin(Op::And, Box::new(x), Box::new(y), pos))).unwrap();
                    return Ok(wrap(pre, e));
                }
                let a = if a.ty == Type::F64 { a } else { self.fit(a, &Type::F32, args[0].pos)? };
                E::new(Type::Bool, K::Math(Math::Finite, vec![a]))
            }
            "bit_and" | "bit_or" | "bit_xor" | "shl" | "shr" | "trailing_zeros" | "reverse_bits" => {
                let (m, n) = match f {
                    "bit_and" => (Math::BitAnd, 2),
                    "bit_or" => (Math::BitOr, 2),
                    "bit_xor" => (Math::BitXor, 2),
                    "shl" => (Math::Shl, 2),
                    "shr" => (Math::Shr, 2),
                    "trailing_zeros" => (Math::TrailingZeros, 1),
                    _ => (Math::ReverseBits, 1),
                };
                count(n)?;
                let mut v = Vec::new();
                for a in args {
                    let e = self.expr(a, Some(&Type::Int))?;
                    v.push(self.fit(e, &Type::Int, a.pos)?);
                }
                int(K::Math(m, v))
            }
            "bits" => {
                count(1)?;
                let a = self.expr(&args[0], Some(&Type::F32))?;
                let a = self.fit(a, &Type::F32, pos)?;
                int(K::Math(Math::FloatBits, vec![a]))
            }
            "powi" => {
                count(2)?;
                let a = self.expr(&args[0], Some(&Type::F32))?;
                let a = self.fit(a, &Type::F32, args[0].pos)?;
                let b = self.expr(&args[1], Some(&Type::Int))?;
                let b = self.fit(b, &Type::Int, args[1].pos)?;
                E::new(Type::F32, K::Math(Math::Powi, vec![a, b]))
            }
            "abs" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                let m = if a.ty == Type::Int { Math::IntAbs } else { Math::Abs };
                if !matches!(a.ty, Type::Int | Type::F32 | Type::F64) {
                    return self.wrong(args[0].pos, &a.ty, &Type::F32);
                }
                E::new(a.ty.clone(), K::Math(m, vec![a]))
            }
            "min" | "max" | "rem_euclid" => {
                if args.len() == 1 {
                    return Err(Fail::new(pos, "K036", format!("`{f}` is given 1 argument"), "it picks between two values, or gathers with for", format!("{f}(for x in xs {{ x }})")));
                }
                count(2)?;
                let lit = matches!(args[0].kind, Kind::Int(_));
                let (mut a, mut b);
                if lit {
                    b = self.expr(&args[1], None)?;
                    a = self.expr(&args[0], Some(&b.ty.clone()))?;
                } else {
                    a = self.expr(&args[0], want.filter(|t| **t == Type::F32))?;
                    b = self.expr(&args[1], Some(&a.ty.clone()))?;
                }
                if matches!(a.ty, Type::F32 | Type::F64) {
                    b = self.fit(b, &a.ty.clone(), args[1].pos)?;
                } else {
                    let t = b.ty.clone();
                    a = self.fit(a, &t, args[0].pos)?;
                }
                let i = a.ty == Type::Int;
                if !i && a.ty != Type::F32 && (a.ty != Type::F64 || f == "rem_euclid") {
                    return self.wrong(args[0].pos, &a.ty, &Type::F32);
                }
                let m = match (f, i) {
                    ("min", false) => Math::Min,
                    ("max", false) => Math::Max,
                    ("min", true) => Math::IntMin,
                    ("max", true) => Math::IntMax,
                    (_, false) => Math::RemEuclid,
                    _ => Math::IntRemEuclid,
                };
                E::new(a.ty.clone(), K::Math(m, vec![a, b]))
            }
            "len" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                if matches!(a.ty, Type::V2 | Type::V3) {
                    return Err(Fail::new(pos, "K030", "len is the number of items in a list", "the length of a vector has another name", "use length(v)"));
                }
                if !matches!(a.ty, Type::List(_)) {
                    return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32)));
                }
                int(K::Len(Box::new(a)))
            }
            "is_empty" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                if !matches!(a.ty, Type::List(_)) {
                    return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32)));
                }
                E::new(Type::Bool, K::Bin(Op::Eq, Box::new(int(K::Len(Box::new(a)))), Box::new(int(K::I(0))), pos))
            }
            "last" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                let Type::List(t) = a.ty.clone() else { return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32))) };
                let mut pre = Vec::new();
                let a = self.once(a, &mut pre);
                let n = int(K::Bin(Op::Sub, Box::new(int(K::Len(Box::new(a.clone())))), Box::new(int(K::I(1))), pos));
                wrap(pre, E::new(*t, K::At(Box::new(a), Box::new(n), pos)))
            }
            "push" => {
                count(2)?;
                let a = self.lend(&args[0], None)?;
                let Type::List(t) = a.ty.clone() else { return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32))) };
                let b = self.expr(&args[1], Some(&t))?;
                let b = self.fit(b, &t, args[1].pos)?;
                E::new(Type::Unit, K::Push(Box::new(a), Box::new(self.own(b))))
            }
            "append" | "extend" => {
                count(2)?;
                let a = self.lend(&args[0], None)?;
                let t = a.ty.clone();
                let b = self.expr(&args[1], Some(&t))?;
                let b = self.fit(b, &t, args[1].pos)?;
                E::new(Type::Unit, K::Append(Box::new(a), Box::new(self.own(b))))
            }
            "truncate" => {
                count(2)?;
                let a = self.lend(&args[0], None)?;
                let b = self.expr(&args[1], Some(&Type::Int))?;
                let b = self.fit(b, &Type::Int, args[1].pos)?;
                E::new(Type::Unit, K::Truncate(Box::new(a), Box::new(b)))
            }
            "reverse" => {
                count(1)?;
                let a = self.lend(&args[0], None)?;
                E::new(Type::Unit, K::Reverse(Box::new(a)))
            }
            // sort_by(&mut xs, |x| number): smallest first. For largest first, use -number
            "sort_by" | "sort" => {
                let a = self.lend(&args[0], None)?;
                let Type::List(t) = a.ty.clone() else { return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32))) };
                let keys = if f == "sort" {
                    count(1)?;
                    if *t != Type::F32 {
                        return Err(Fail::new(pos, "K030", format!("no number is known to sort {} by", self.say(&t)), "sort only takes lists of f32", "sort_by(&mut xs, |x| number)"));
                    }
                    E::new(a.ty.clone(), K::Copy(Box::new(a.clone())))
                } else {
                    count(2)?;
                    let Kind::Lambda(p, body) = &args[1].kind else {
                        return Err(Fail::new(args[1].pos, "K030", "the second argument of sort_by is |x| number", "it says which number to order by", "sort_by(&mut xs, |x| x.at)"));
                    };
                    let l = Loop { pat: Pat::Name(p.first().cloned().unwrap_or_default()), inout: false, over: Over::List(if let Kind::Mut(x) = &args[0].kind { (**x).clone() } else { args[0].clone() }), body: Block { stmts: Vec::new(), last: Some(body.clone()) } };
                    let k = self.gather(Gather::List, &l, pos, None)?;
                    let Type::List(t) = &k.ty else { unreachable!() };
                    if !matches!(**t, Type::Int | Type::F32 | Type::F64) {
                        return self.wrong(body.pos, t, &Type::F32);
                    }
                    k
                };
                E::new(Type::Unit, K::SortBy(Box::new(a), Box::new(keys)))
            }
            "Some" => {
                count(1)?;
                let w = if let Some(Type::Opt(t)) = want { Some((**t).clone()) } else { None };
                let a = self.expr(&args[0], w.as_ref())?;
                let a = if let Some(w) = &w { self.fit(a, w, args[0].pos)? } else { a };
                let a = self.own(a);
                E::new(Type::Opt(Box::new(a.ty.clone())), K::Some(Box::new(a)))
            }
            "is_some" | "is_none" | "unwrap" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                let Type::Opt(t) = a.ty.clone() else {
                    return Err(Fail::new(pos, "K030", format!("{} always has a value", self.say(&a.ty)), format!("`{f}` is only for a value that may be missing (T?)"), "use it as it is"));
                };
                match f {
                    "unwrap" => {
                        let mut pre = Vec::new();
                        let a = self.once(a, &mut pre);
                        wrap(pre, E::new(*t, K::Unwrap(Box::new(a), pos)))
                    }
                    "is_some" => E::new(Type::Bool, K::IsSome(Box::new(a))),
                    _ => E::new(Type::Bool, K::Not(Box::new(E::new(Type::Bool, K::IsSome(Box::new(a)))))),
                }
            }
            "clone" | "copy" | "to_vec" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                self.own(a)
            }
            "rng" => {
                count(2)?;
                let a = self.expr(&args[0], Some(&Type::Int))?;
                let a = self.fit(a, &Type::Int, args[0].pos)?;
                let b = self.expr(&args[1], Some(&Type::Int))?;
                let b = self.fit(b, &Type::Int, args[1].pos)?;
                E::new(Type::Tuple(vec![Type::Int, Type::Int]), K::Rng(Box::new(a), Box::new(b)))
            }
            "rand" => {
                count(1)?;
                let a = self.lend(&args[0], Some(&Type::Tuple(vec![Type::Int, Type::Int])))?;
                E::new(Type::F32, K::Rand(Box::new(a)))
            }
            _ => return self.unknown(f, pos, true),
        })
    }
}

const BUILTIN: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "exp", "ln", "sqrt", "floor", "ceil", "round", "trunc", "signum", "fract", "atan2", "powf", "powi", "hypot", "f32", "int", "is_finite", "abs", "min", "max", "rem_euclid", "f64", "bit_and", "bit_or", "bit_xor", "shl", "shr", "trailing_zeros", "reverse_bits",
    "len", "is_empty", "last", "push", "append", "truncate", "reverse", "sort_by", "sort", "is_some", "is_none", "unwrap", "rng", "rand", "any", "all", "sum", "count", "first",
];

fn wrap(pre: Vec<S>, e: E) -> E {
    if pre.is_empty() {
        return e;
    }
    let ty = e.ty.clone();
    if ty == Type::Unit {
        let mut pre = pre;
        pre.push(S::Expr(e));
        return E::new(ty, K::Block(None, pre, None));
    }
    E::new(ty, K::Block(None, pre, Some(Box::new(e))))
}

fn strip(e: E) -> E {
    match e.k {
        K::Block(None, s, Some(l)) if s.is_empty() => *l,
        _ => e,
    }
}

/// Whether this expression contains an exit to that label
fn leaves(e: &E, l: usize) -> bool {
    let mut hit = false;
    walk(e, &mut |s| hit |= matches!(s, S::Leave(k, _) if *k == l));
    hit
}

/// Every line in an expression
pub fn walk(e: &E, f: &mut impl FnMut(&S)) {
    each(e, &mut |x| {
        if let K::Block(_, v, _) = &x.k {
            v.iter().for_each(|s| stmts(s, f));
        }
    });
    fn stmts(s: &S, f: &mut impl FnMut(&S)) {
        f(s);
        match s {
            S::Range(_, _, _, b) | S::While(_, b) => b.iter().for_each(|s| stmts(s, f)),
            _ => {}
        }
    }
}

/// Every expression in an expression, including those inside lines
pub fn each(e: &E, f: &mut impl FnMut(&E)) {
    fn st(s: &S, f: &mut impl FnMut(&E)) {
        match s {
            S::Let(_, e) | S::Expr(e) => each(e, f),
            S::Set(a, b) => {
                each(a, f);
                each(b, f);
            }
            S::Range(_, a, b, v) => {
                each(a, f);
                each(b, f);
                v.iter().for_each(|s| st(s, f));
            }
            S::While(a, v) => {
                each(a, f);
                v.iter().for_each(|s| st(s, f));
            }
            S::Return(e) | S::Leave(_, e) => e.iter().for_each(|e| each(e, f)),
            S::Must(e, v, ..) => {
                each(e, f);
                v.iter().for_each(|x| each(&x.1, f));
            }
            S::Break | S::Continue => {}
        }
    }
    f(e);
    match &e.k {
        K::F(_) | K::D(_) | K::I(_) | K::B(_) | K::S(_) | K::Local(_) | K::None => {}
        K::Field(a, _) | K::Comp(a, _) | K::Neg(a) | K::Not(a) | K::Mut(a) | K::Some(a) | K::IsSome(a) | K::Unwrap(a, _) | K::Len(a) | K::Reverse(a) | K::Copy(a) | K::Rand(a) => each(a, f),
        K::CompAt(a, b, _) | K::At(a, b, _) | K::Bin(_, a, b, _) | K::Fill(a, b) | K::Push(a, b) | K::Append(a, b) | K::Truncate(a, b) | K::SortBy(a, b) | K::Rng(a, b) => {
            each(a, f);
            each(b, f);
        }
        K::Slice(a, i, j, _) => {
            each(a, f);
            i.iter().chain(j).for_each(|e| each(e, f));
        }
        K::Math(_, v) | K::Call(_, v) | K::Shape(v, _) | K::Tuple(v) | K::Vec(v) | K::List(v) => v.iter().for_each(|e| each(e, f)),
        K::If(a, b, c) => {
            each(a, f);
            each(b, f);
            each(c, f);
        }
        K::Block(_, v, l) => {
            v.iter().for_each(|s| st(s, f));
            l.iter().for_each(|e| each(e, f));
        }
    }
}
