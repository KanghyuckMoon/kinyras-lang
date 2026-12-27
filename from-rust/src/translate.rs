//! Writes one Rust item as Kinyras. What it cannot write is noted with its place, and the rest is still read, so that one pass over
//! a function finds everything that is in the way.
use crate::iter::It;
use crate::types::{Sig, Ty, Types, segments};
use crate::world::{Id, Mod, What};
use proc_macro2::Span;
use quote::ToTokens;
use std::collections::{BTreeSet, HashMap, HashSet};
use syn::spanned::Spanned;

/// Something in the way
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gap {
    /// The language lacks it. Otherwise only this program does not know how to write it
    pub language: bool,
    pub what: String,
    pub line: usize,
}

pub struct Done {
    /// Names of other items stand between `\u{1}` and `\u{2}` as numbers
    pub text: String,
    pub uses: BTreeSet<Id>,
    pub gaps: Vec<Gap>,
    /// It takes a closure, so it lives inside its callers
    pub open: bool,
}

/// An expression: its text, its type and how tightly it binds
#[derive(Clone, Debug)]
pub struct X {
    pub s: String,
    pub t: Ty,
    pub p: u8,
}
pub const ATOM: u8 = 10;
const UNARY: u8 = 9;

impl X {
    pub fn new(s: impl Into<String>, t: Ty) -> X {
        X { s: s.into(), t, p: ATOM }
    }
    /// With brackets if it binds less tightly than its place
    pub fn at(&self, p: u8) -> String {
        if self.p < p || p > 0 && ["{", "if ", "match "].iter().any(|b| self.s.starts_with(b)) { format!("({})", self.s) } else { self.s.clone() }
    }
}

pub type Key = (usize, usize);
pub fn key(s: Span) -> Key {
    (s.start().line, s.start().column)
}

#[derive(Clone)]
pub struct Local {
    pub kin: String,
    pub ty: Ty,
    pub key: Key,
}

pub struct Tx<'a> {
    pub ts: &'a Types<'a>,
    pub id: Id,
    pub at: Mod,
    pub me: Option<syn::Type>,
    pub scope: Vec<HashMap<String, Local>>,
    /// Lines that must come before the statement being written. None where there is no such place
    pub pre: Option<Vec<String>>,
    pub gaps: Vec<Gap>,
    pub uses: BTreeSet<Id>,
    pub ret: Ty,
    /// Types of names, found out in an earlier pass from how they are used
    pub known: HashMap<Key, Ty>,
    pub grew: bool,
    /// The last pass: a number that is still open becomes an f32
    pub last: bool,
    pub f64s: bool,
    /// Names that a local must not have
    pub taken: HashSet<String>,
    pub fresh: usize,
    /// Inside a closure `return` means something else
    pub inner: usize,
    lines: &'a [&'a str],
    line: usize,
}

pub fn name_of(id: Id) -> String {
    format!("\u{1}{id}\u{2}")
}

const BUILTIN: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log2", "sqrt", "floor", "ceil", "round", "trunc", "signum", "fract", "atan2", "powf", "powi", "hypot", "f32", "int", "is_finite", "abs",
    "min", "max", "rem_euclid", "f64", "bit_and", "bit_or", "bit_xor", "shl", "shr", "trailing_zeros", "reverse_bits", "bits", "len", "is_empty", "last", "push", "append", "truncate", "reverse", "sort", "sort_by", "is_some",
    "u8", "u16", "u32", "i32", "from_bits", "is_none", "unwrap", "rng", "rand", "enumerate", "zip", "sum", "count", "any", "all", "first", "dot", "length", "cross", "norm_or", "clamp", "lerp", "smoothstep", "tangent_part", "to_radians", "to_degrees", "first_below",
    // words of the grammar
    "map", "set", "get", "insert", "or_insert", "remove", "contains", "keys", "values", "clear", "format", "to_string", "parse", "ok", "ok_or", "ok_or_else", "map_err", "is_ok", "is_err", "Ok", "Err", "str",
    "trim", "trim_start", "trim_end", "starts_with", "ends_with", "find", "rfind", "split", "split_whitespace", "lines", "chars", "bytes", "split_once", "rsplit_once", "strip_prefix", "strip_suffix", "replace", "repeat", "join",
    "to_lowercase", "to_uppercase", "to_ascii_lowercase", "to_ascii_uppercase", "from_utf8", "char", "code", "is_alphabetic", "is_numeric", "is_alphanumeric", "is_whitespace", "is_uppercase", "is_lowercase", "is_ascii_alphabetic",
    "is_ascii_alphanumeric", "is_ascii_digit", "is_ascii_hexdigit", "is_ascii_uppercase", "is_ascii_lowercase", "is_ascii_punctuation", "read_json", "read_toml", "write_json", "write_json_pretty", "write_toml",
    "value", "act", "way", "check", "var", "must", "par", "for", "match", "matches", "in", "truth", "same", "reads", "outside", "kept", "store", "tick", "frame", "copy", "clone",
];

/// Writes the item. `f64s` reads open decimals as f64, for a second try
pub fn item(ts: &Types, id: Id, f64s: bool) -> Done {
    let i = &ts.w.items[id];
    let file = &ts.w.files[i.file];
    let lines: Vec<&str> = file.text.lines().collect();
    let mut known = HashMap::new();
    let mut last = false;
    for round in 0.. {
        let mut t = Tx {
            ts,
            id,
            at: i.at.clone(),
            me: None,
            scope: vec![HashMap::new()],
            pre: None,
            gaps: Vec::new(),
            uses: BTreeSet::new(),
            ret: Ty::Unit,
            known: std::mem::take(&mut known),
            grew: false,
            last,
            f64s,
            taken: BUILTIN.iter().copied().chain(kinyras::text::OPS.iter().map(|o| o.name)).map(String::from).collect(),
            fresh: 0,
            inner: 0,
            lines: &lines,
            line: i.lines.0,
        };
        let (text, open) = t.whole(id);
        if last || (!t.grew && { last = true; false }) || round > 7 && { last = true; false } {
            t.gaps.sort();
            t.gaps.dedup();
            return Done { text, uses: t.uses, gaps: t.gaps, open };
        }
        known = t.known;
    }
    unreachable!()
}

fn docs(a: &[syn::Attribute]) -> String {
    let mut o = String::new();
    for a in a {
        if let (true, syn::Meta::NameValue(v)) = (a.path().is_ident("doc"), &a.meta) {
            if let syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) = &v.value {
                o += &format!("// {}\n", s.value().trim());
            }
        }
    }
    o
}

struct Calls(HashSet<String>);
impl<'a> syn::visit::Visit<'a> for Calls {
    fn visit_expr_call(&mut self, e: &'a syn::ExprCall) {
        if let syn::Expr::Path(p) = &*e.func {
            self.0.insert(p.path.segments.last().unwrap().ident.to_string());
        }
        syn::visit::visit_expr_call(self, e);
    }
}

impl<'a> Tx<'a> {
    // ---- items ----

    fn whole(&mut self, id: Id) -> (String, bool) {
        let ts = self.ts;
        let i = &ts.w.items[id];
        match &i.what {
            What::Fn(f) => self.function(id, &f.attrs, &f.block),
            What::Method { owner, f, .. } => {
                self.me = Some((**owner).clone());
                self.function(id, &f.attrs, &f.block)
            }
            What::Const { ty, value, owner } => {
                self.me = owner.as_ref().map(|o| (**o).clone());
                let t = self.ts.ty(&self.at, self.me.as_ref(), ty);
                self.needs(&t, ty.span());
                self.ret = t.clone();
                let x = self.e(value, Some(&t));
                (format!("value {} -> {} {{ {} }}\n", name_of(id), self.say(&t), listed(self, x)), false)
            }
            What::Struct(s) => {
                self.shape_gaps(id, s.ident.span());
                if let Some(d) = self.data_shape(id) {
                    return (docs(&s.attrs) + &d, false);
                }
                let v: Vec<String> = ts.fields(id).iter().zip(&s.fields).map(|((n, t), f)| format!("    {}: {},\n", field(n), self.shared(&f.ty, t))).collect();
                (format!("{}value {} {{\n{}}}\n", docs(&s.attrs), name_of(id), v.concat()), false)
            }
            What::Enum(e) => {
                self.shape_gaps(id, e.ident.span());
                if let Some(d) = self.data_shape(id) {
                    return (docs(&e.attrs) + &d, false);
                }
                let mut o = format!("{}value {} {{\n", docs(&e.attrs), name_of(id));
                for v in &e.variants {
                    let ty = |f: &syn::Field, s: &mut Self| {
                        let t = s.ts.ty(&s.at, None, &f.ty);
                        s.shared(&f.ty, &t)
                    };
                    o += &format!("    {}", v.ident);
                    match &v.fields {
                        syn::Fields::Named(n) => o += &format!(" {{ {} }}", n.named.iter().map(|f| format!("{}: {}", f.ident.as_ref().unwrap(), ty(f, self))).collect::<Vec<_>>().join(", ")),
                        syn::Fields::Unnamed(n) => o += &format!("({})", n.unnamed.iter().map(|f| ty(f, self)).collect::<Vec<_>>().join(", ")),
                        syn::Fields::Unit => {}
                    }
                    o += ",\n";
                }
                (o + "}\n", false)
            }
            What::Trait(t) => {
                self.shape_gaps(id, t.ident.span());
                let mut o = format!("{}trait {} {{\n", docs(&t.attrs), name_of(id));
                for f in ts.promises(id) {
                    let n = f.sig.ident.to_string();
                    if taken(&n) {
                        self.own("a method with the name of something built in", f.sig.ident.span());
                    }
                    self.me = syn::parse_str(&i.name).ok();
                    let sig = ts.promise(id, &n).unwrap();
                    self.scope.push(HashMap::new());
                    match &f.default {
                        Some(b) => o += &self.value(&n, &sig, &f.attrs, b),
                        None => o += &format!("{};\n", self.head(&n, &sig)),
                    }
                    self.scope.pop();
                }
                (o + "}\n", false)
            }
            What::Impl { owner, of } => (self.tie(owner, of).unwrap_or_default(), false),
            What::Alias(_) => (String::new(), false),
            What::Other(w) => {
                self.gaps.push(Gap { language: true, what: w.to_string(), line: i.lines.0 });
                (String::new(), false)
            }
        }
    }
    fn shape_gaps(&mut self, id: Id, s: Span) {
        for g in self.ts.gaps(id) {
            self.lang(&g, s);
        }
    }

    fn function(&mut self, id: Id, attrs: &[syn::Attribute], body: &syn::Block) -> (String, bool) {
        let sig: std::rc::Rc<Sig> = self.ts.sig(id);
        for g in &sig.no {
            self.lang(g, body.span());
        }
        let mut c = Calls(HashSet::new());
        syn::visit::Visit::visit_block(&mut c, body);
        self.taken.extend(c.0);
        let open = sig.params.iter().any(|p| matches!(p.ty, Ty::Fn(..))) || {
            // which shape it was is not known to a comparison
            let mut all = BTreeSet::new();
            sig.params.iter().map(|p| &p.ty).chain([&sig.ret]).for_each(|t| self.ts.shapes(t, &mut all));
            all.iter().any(|i| matches!(self.ts.w.items[*i].what, What::Trait(_)))
        };
        let text = self.lines[self.ts.w.items[id].lines.0 - 1..self.ts.w.items[id].lines.1.min(self.lines.len())].join("\n");
        if text.contains("f64") && !text.contains("f32") && !sig.params.iter().map(|p| &p.ty).chain([&sig.ret]).any(|t| matches!(t, Ty::F32 | Ty::Vec(..))) {
            self.f64s = true;
        }
        (self.value(&name_of(id), &sig, attrs, body), open)
    }
    /// The first line of a method that has no body
    fn head(&mut self, name: &str, sig: &Sig) -> String {
        let p: Vec<String> = sig.params.iter().enumerate().map(|(k, p)| {
            let lend = if p.inout { "&mut " } else { "" };
            if k == 0 { return format!("{lend}self") }
            format!("p{k}_: {lend}{}", self.say(&p.ty))
        }).collect();
        format!("value {name}({}){}", p.join(", "), if sig.ret == Ty::Unit { String::new() } else { format!(" -> {}", self.say(&sig.ret)) })
    }
    /// `impl` of a trait for a shape: every method is the value that the shape's own function became
    fn tie(&mut self, owner: &syn::Type, of: &syn::Path) -> Option<String> {
        let (ts, s) = (self.ts, of.span());
        let Some(t) = ts.w.item(&self.at, &crate::types::segments(of), |w| matches!(w, What::Trait(_))) else {
            return None;
        };
        let Ty::Shape(o) = ts.ty(&self.at, None, owner) else {
            self.gap("traits for what is no shape", s);
            return None;
        };
        self.uses.extend([t, o]);
        let mut r = format!("impl {} for {} {{\n", name_of(t), name_of(o));
        for f in ts.promises(t) {
            let n = f.sig.ident.to_string();
            let own = ts.w.methods.get(&(o, n.clone())).and_then(|v| v.iter().find(|m| matches!(&ts.w.items[**m].what, What::Method { of: Some(x), .. } if ts.w.item(&ts.w.items[**m].at, &crate::types::segments(x), |w| matches!(w, What::Trait(_))) == Some(t))).copied());
            // the trait's own body is used
            let Some(m) = own else { continue };
            self.uses.insert(m);
            let sig = ts.sig(m);
            let given: Vec<String> = sig.params.iter().enumerate().map(|(k, p)| format!("{}{}", if p.inout { "&mut " } else { "" }, if k == 0 { "self".into() } else { format!("p{k}_") })).collect();
            r += &format!("{} {{ {}({}){} }}\n", self.head(&n, &sig), name_of(m), given.join(", "), if sig.ret == Ty::Unit { ";" } else { "" });
        }
        Some(r + "}\n")
    }
    fn value(&mut self, name: &str, sig: &Sig, attrs: &[syn::Attribute], body: &syn::Block) -> String {
        let method = name.starts_with(|c: char| c.is_alphabetic());
        self.ret = sig.ret.clone();
        let mut start = Vec::new();
        let mut params = Vec::new();
        for p in &sig.params {
            let t = if matches!(p.ty, Ty::Fn(..)) { "any".into() } else { self.say(&p.ty) };
            let lend = if p.inout { "&mut " } else { "" };
            match strip(&p.pat) {
                syn::Pat::Ident(n) if n.subpat.is_none() => {
                    let k = self.name(&n.ident, p.ty.clone());
                    params.push(if method && k == "self" { format!("{lend}self") } else { format!("{k}: {lend}{t}") });
                    if n.mutability.is_some() && !matches!(p.ty, Ty::Fn(..)) && !p.inout {
                        start.push(format!("var {k} = {k};"));
                    }
                }
                other => {
                    let k = self.new_name();
                    params.push(format!("{k}: {lend}{t}"));
                    start.extend(self.bind(other, X::new(k, p.ty.clone())));
                }
            }
        }
        self.line = body.span().start().line;
        let ret = sig.ret.clone();
        let b = self.block_with(body, Some(&ret), start).0;
        let b = if b == "{\n\n}" { "{ return; }".into() } else { b };
        let ret = if ret == Ty::Unit { String::new() } else { format!("-> {} ", self.say(&ret)) };
        format!("{}value {name}({}) {ret}{b}\n", docs(attrs), params.join(", "))
    }

    // ---- notes ----

    pub fn lang(&mut self, what: &str, s: Span) {
        self.gaps.push(Gap { language: true, what: what.into(), line: s.start().line });
    }
    /// Not a gap of the language: this program does not know how to write it
    pub fn own(&mut self, what: impl Into<String>, s: Span) -> X {
        self.gaps.push(Gap { language: false, what: what.into(), line: s.start().line });
        X::new("?", Ty::Unknown)
    }
    pub fn gap(&mut self, what: &str, s: Span) -> X {
        self.lang(what, s);
        X::new("?", Ty::Unknown)
    }
    fn needs(&mut self, t: &Ty, s: Span) {
        for g in self.ts.needs(t) {
            self.lang(&g, s);
        }
    }

    /// The type of a field. `Arc` changes no answer, but without it every holder has a copy
    fn shared(&mut self, r: &syn::Type, t: &Ty) -> String {
        let s = self.say(t);
        if matches!(r, syn::Type::Path(p) if p.path.segments.last().unwrap().ident == "Arc") && !matches!(t, Ty::Path) { format!("Arc<{s}>") } else { s }
    }
    /// A type in Kinyras
    pub fn say(&mut self, t: &Ty) -> String {
        match t {
            Ty::Unknown | Ty::No(_) | Ty::Unit | Ty::Never => "?".into(),
            Ty::Bool => "bool".into(),
            Ty::Int(_) => t.narrow().map_or("int", |n| n.0).into(),
            Ty::F32 => "f32".into(),
            Ty::F64 => "f64".into(),
            Ty::Str | Ty::Char | Ty::Path => "str".into(),
            Ty::Json => "Json".into(),
            Ty::Map(k, v) => format!("map<{}, {}>", self.say(k), self.say(v)),
            Ty::Set(k) => format!("set<{}>", self.say(k)),
            Ty::Res(t, e) => {
                let t = if **t == Ty::Unit { "()".into() } else { self.say(t) };
                if **e == Ty::Str { format!("{t}!") } else { format!("Result<{t}, {}>", self.say(e)) }
            }
            Ty::Vec(_, n) => format!("v{n}"),
            Ty::List(t) => format!("[{}]", self.say(t)),
            Ty::Arr(t, n) => format!("[{}; {n}]", self.say(t)),
            Ty::Opt(t) => format!("{}?", self.say(t)),
            Ty::Tuple(v) => format!("({})", v.iter().map(|t| self.say(t)).collect::<Vec<_>>().join(", ")),
            Ty::Shape(i) => {
                self.uses.insert(*i);
                name_of(*i)
            }
            Ty::Fn(..) => "any".into(),
        }
    }

    // ---- names ----

    pub fn new_name(&mut self) -> String {
        self.fresh += 1;
        format!("t{}_", self.fresh)
    }
    /// Declares a name, and gives how it is written
    pub fn name(&mut self, n: &syn::Ident, ty: Ty) -> String {
        let r = n.to_string();
        let r = r.strip_prefix("r#").unwrap_or(&r).to_string();
        let kin = if self.taken.contains(&r) || !r.is_ascii() { format!("{}_", r.chars().map(|c| if c.is_ascii() { c.to_string() } else { format!("u{:x}", c as u32) }).collect::<String>()) } else { r.clone() };
        self.put(&r, Local { kin: kin.clone(), ty, key: key(n.span()) });
        kin
    }
    pub fn put(&mut self, n: &str, mut l: Local) {
        if let Some(t) = self.known.get(&l.key) {
            l.ty.learn(t);
        }
        self.scope.last_mut().unwrap().insert(n.into(), l);
    }
    pub fn find(&self, n: &str) -> Option<&Local> {
        self.scope.iter().rev().find_map(|s| s.get(n))
    }
    /// The expression turned out to have this type
    pub fn learn(&mut self, e: &syn::Expr, t: &Ty) {
        if matches!(t, Ty::Unknown | Ty::Never) {
            return;
        }
        match e {
            syn::Expr::Reference(r) => self.learn(&r.expr, t),
            syn::Expr::Paren(r) => self.learn(&r.expr, t),
            syn::Expr::Unary(syn::ExprUnary { op: syn::UnOp::Deref(_), expr, .. }) => self.learn(expr, t),
            syn::Expr::MethodCall(m) if m.method == "clone" => self.learn(&m.receiver, t),
            syn::Expr::Index(i) => self.learn(&i.expr, &Ty::List(Box::new(t.clone()))),
            syn::Expr::Tuple(v) => {
                if let Ty::Tuple(t) = t {
                    v.elems.iter().zip(t).for_each(|(e, t)| self.learn(e, t));
                }
            }
            syn::Expr::Call(c) if c.args.len() == 1 && matches!(&*c.func, syn::Expr::Path(p) if p.path.is_ident("Some")) => {
                if let Ty::Opt(t) = t {
                    self.learn(&c.args[0], t);
                }
            }
            syn::Expr::Call(c) if c.args.len() == 1 && matches!(&*c.func, syn::Expr::Path(p) if p.path.is_ident("Ok")) => {
                if let Ty::Res(t, _) = t {
                    self.learn(&c.args[0], t);
                }
            }
            syn::Expr::Path(p) => {
                let Some(n) = p.path.get_ident().map(|i| i.to_string()) else { return };
                let Some(l) = self.scope.iter_mut().rev().find_map(|s| s.get_mut(&n)) else { return };
                if !l.ty.learn(t) {
                    return;
                }
                let (k, ty) = (l.key, l.ty.clone());
                self.grew |= self.known.insert(k, ty.clone()) != Some(ty);
            }
            _ => {}
        }
    }

    // ---- blocks and statements ----

    /// The comment lines of the source above this line that were not written yet
    fn comments(&mut self, to: usize, out: &mut Vec<String>) {
        while self.line < to {
            if let Some(l) = self.lines.get(self.line - 1).map(|l| l.trim()) {
                if l.starts_with("//") && !l.starts_with("///") {
                    out.push(l.into());
                }
            }
            self.line += 1;
        }
    }

    pub fn block(&mut self, b: &syn::Block, want: Option<&Ty>) -> (String, Ty) {
        self.block_with(b, want, Vec::new())
    }
    pub fn block_with(&mut self, b: &syn::Block, want: Option<&Ty>, before: Vec<String>) -> (String, Ty) {
        let (mut v, x) = self.body(b, want);
        v.splice(0..0, before);
        let t = x.t.clone();
        if !x.s.is_empty() {
            v.push(x.s);
        }
        (format!("{{\n{}\n}}", v.join("\n")), t)
    }
    /// The statements, and the last expression (its text is empty if there is none)
    pub fn body(&mut self, b: &syn::Block, want: Option<&Ty>) -> (Vec<String>, X) {
        self.scope.push(HashMap::new());
        let r = self.stmts(&b.stmts, want);
        self.scope.pop();
        r
    }
    pub fn stmts(&mut self, b: &[syn::Stmt], want: Option<&Ty>) -> (Vec<String>, X) {
        let mut out = Vec::new();
        let mut last = X::new("", Ty::Unit);
        let old = self.pre.take();
        for (k, s) in b.iter().enumerate() {
            self.comments(s.span().start().line, &mut out);
            self.pre = Some(Vec::new());
            let mut v = Vec::new();
            match s {
                syn::Stmt::Local(l) => self.local(l, &mut v),
                syn::Stmt::Item(syn::Item::Use(_)) => {}
                syn::Stmt::Item(syn::Item::Const(c)) => {
                    let t = self.ts.ty(&self.at, self.me.as_ref(), &c.ty);
                    self.needs(&t, c.span());
                    let x = self.e(&c.expr, Some(&t));
                    let ty = self.say(&t);
                    let k = self.name(&c.ident, t);
                    v.push(format!("let {k}: {ty} = {};", x.s));
                }
                syn::Stmt::Item(i) => _ = self.own("an item inside a function", i.span()),
                syn::Stmt::Expr(e, semi) => {
                    if semi.is_none() && k + 1 == b.len() {
                        last = self.e(e, want);
                        if let Some(w) = want {
                            self.learn(e, w);
                            if last.t == Ty::Unknown {
                                last.t = w.clone();
                            }
                        }
                        if matches!(last.t, Ty::Unit | Ty::Never) && !last.s.is_empty() && !last.s.ends_with('}') && !last.s.ends_with(';') {
                            last.s.push(';');
                        }
                        if let (syn::Expr::Loop(_), Ty::Never, Some(w)) = (e, &last.t, want) {
                            // the end is never reached, but it needs a value
                            v.push(last.s.clone());
                            last = match self.zero(w) {
                                Some(z) => X::new(z, w.clone()),
                                None => self.own("a value after a loop without an end", e.span()),
                            };
                        }
                        last = X { s: listed(self, last.clone()), ..last };
                    } else {
                        let x = self.e(e, None);
                        if x.t == Ty::Never {
                            last.t = Ty::Never;
                        }
                        if !x.s.is_empty() {
                            v.push(if x.s.ends_with(';') || x.s.ends_with('}') && x.s.starts_with("for ") || x.s.ends_with('}') && matches!(e, syn::Expr::If(_) | syn::Expr::Match(_) | syn::Expr::ForLoop(_) | syn::Expr::While(_) | syn::Expr::Loop(_) | syn::Expr::Block(_)) { x.s } else { format!("{};", x.s) });
                        }
                    }
                }
                syn::Stmt::Macro(m) => {
                    let semi = m.semi_token.is_some() || k + 1 < b.len();
                    let x = self.mac(&m.mac, if semi { None } else { want });
                    if x.t == Ty::Never {
                        last.t = Ty::Never;
                    }
                    if semi || x.t == Ty::Unit || x.t == Ty::Never {
                        if !x.s.is_empty() {
                            v.push(if x.s.ends_with(';') { x.s } else { format!("{};", x.s) });
                        }
                    } else {
                        last = X { s: listed(self, x.clone()), ..x };
                    }
                }
            }
            out.extend(self.pre.take().unwrap());
            out.extend(v);
        }
        self.pre = old;
        (out, last)
    }

    fn local(&mut self, l: &syn::Local, out: &mut Vec<String>) {
        let (pat, ty) = match &l.pat {
            syn::Pat::Type(t) => (&*t.pat, Some(self.ts.ty(&self.at, self.me.as_ref(), &t.ty))),
            p => (p, None),
        };
        if let Some(t) = &ty {
            self.needs(t, l.span());
        }
        let ty = ty.filter(|t| *t != Ty::Unknown);
        let Some(init) = &l.init else {
            // `let x;` that is filled later
            let syn::Pat::Ident(n) = pat else {
                self.own("let without a value", l.span());
                return;
            };
            let t = ty.or_else(|| self.known.get(&key(n.ident.span())).cloned()).unwrap_or(Ty::Unknown);
            let z = self.zero(&t);
            let k = self.name(&n.ident, t.clone());
            match z {
                Some(z) => {
                    let s = self.say(&t);
                    out.push(format!("var {k}: {s} = {z};"));
                }
                None if t == Ty::Unknown && !self.last => {}
                None => _ = self.own("let without a value", l.span()),
            }
            return;
        };
        // a closure with a name
        if let (syn::Pat::Ident(n), syn::Expr::Closure(c)) = (pat, &*init.expr) {
            return self.closure(&n.ident, c, out);
        }
        // `let p = &mut xs[i];`: the name stands for the place
        if let (syn::Pat::Ident(n), syn::Expr::Reference(r)) = (pat, &*init.expr) {
            if r.mutability.is_some() {
                let x = self.e(&r.expr, None);
                let mut fixed = Moves(false);
                syn::visit::Visit::visit_expr(&mut fixed, &r.expr);
                if fixed.0 {
                    self.own("a place kept in a name", r.span());
                }
                self.put(&n.ident.to_string(), Local { kin: x.at(ATOM), ty: x.t, key: key(n.ident.span()) });
                return;
            }
        }
        if let (syn::Expr::MethodCall(_), None) = (&*init.expr, &ty) {
            match (pat, &init.diverge) {
                (syn::Pat::Ident(n), None) => {
                    if let Some(x) = self.place_of(&init.expr) {
                        self.put(&n.ident.to_string(), Local { kin: x.at(ATOM), ty: x.t, key: key(n.ident.span()) });
                        return;
                    }
                }
                (syn::Pat::TupleStruct(p), Some((_, other))) if p.path.is_ident("Some") => {
                    if let (Some((there, x)), syn::Pat::Ident(n), syn::Expr::Block(b)) = (self.lent(&init.expr), strip(&p.elems[0]), &**other) {
                        let o = self.block(&b.block, None).0;
                        out.push(format!("if !({there}) {o}"));
                        self.put(&n.ident.to_string(), Local { kin: x.at(ATOM), ty: x.t, key: key(n.ident.span()) });
                        return;
                    }
                }
                _ => {}
            }
        }
        if crate::iter::is_iter(&init.expr) {
            let x = self.own("an iterator kept in a name", init.expr.span());
            self.bind(pat, x);
            return;
        }
        // `let v = e?;` for a value that may be missing
        let (scope, pre) = (self.scope.clone(), self.pre.clone());
        let mut x = self.e_(&init.expr, ty.as_ref());
        if ty.is_none() && x.t.known() && x.t.told() && matches!(pat, syn::Pat::Ident(_)) && !matches!(&*init.expr, syn::Expr::Lit(_) | syn::Expr::Call(_) | syn::Expr::MethodCall(_)) {
            // now that the type is known, the parts can be read with it
            let t = x.t.clone();
            (self.scope, self.pre) = (scope, pre);
            x = self.e_(&init.expr, Some(&t));
        }
        let mut t = ty.unwrap_or_else(|| x.t.clone());
        t.learn(&x.t);
        let x = self.as_wanted(x, &t);
        if let Some((_, other)) = &init.diverge {
            let (o, _) = match &**other {
                syn::Expr::Block(b) => self.block(&b.block, None),
                e => {
                    let x = self.e(e, None);
                    (format!("{{ {}; }}", x.s), Ty::Never)
                }
            };
            let p = self.pattern(pat, &t);
            out.push(format!("let {p} = {} else {o};", x.s));
            return;
        }
        if t == Ty::Unit {
            out.push(format!("{};", x.s));
            return;
        }
        // before the last pass an open decimal stays open
        let open = open_number(&init.expr) && !self.last && !self.f64s && matches!(pat, syn::Pat::Ident(_)) && !matches!(&l.pat, syn::Pat::Type(_));
        if let syn::Pat::Ident(n) = pat {
            if n.subpat.is_none() {
                let k = key(n.ident.span());
                if let Some(kt) = self.known.get(&k) {
                    if open_number(&init.expr) {
                        t = kt.clone();
                    } else {
                        t.learn(&kt.clone());
                    }
                }
                let var = if n.mutability.is_some() { "var" } else { "let" };
                let xs = if open_number(&init.expr) && (t.float() || t.narrow().is_some()) { self.e(&init.expr, Some(&t)).s } else { x.s.clone() };
                let bare = matches!(&t, Ty::List(_) | Ty::Opt(_)) && (xs.starts_with('[') && !xs.starts_with("[for") || xs == "None") || xs.contains("None") && matches!(t, Ty::Opt(_)) || matches!(&t, Ty::Map(..) | Ty::Set(_)) && (xs.contains("map()") || xs.contains("set()")) || matches!(t, Ty::Res(..)) && (xs.contains("Ok(") || xs.contains("Err("));
                // an array, a small integer written out
                let told = t.told() && (t.narrow().is_some() && xs.chars().all(|c| c.is_ascii_digit()) || !matches!(&*init.expr, syn::Expr::Path(_) | syn::Expr::Call(_) | syn::Expr::MethodCall(_) | syn::Expr::Field(_) | syn::Expr::Index(_) | syn::Expr::Cast(_)) || xs.starts_with(['[', '{']) || xs.starts_with("Some") || xs.starts_with("if ") || xs.starts_with("match "));
                let say = if (bare || told || matches!(&l.pat, syn::Pat::Type(_))) && t.known() { format!(": {}", self.say(&t)) } else { String::new() };
                if bare && !t.known() && self.last {
                    self.own("a list, a map or an option whose type is not known", l.span());
                }
                let kin = self.name(&n.ident, if open { Ty::Unknown } else { t });
                out.push(format!("{var} {kin}{say} = {xs};"));
                return;
            }
        }
        out.extend(self.bind(pat, X { t, ..x }));
    }

    pub fn closure(&mut self, n: &syn::Ident, c: &syn::ExprClosure, out: &mut Vec<String>) {
        let at = key(n.span());
        self.scope.push(HashMap::new());
        let mut names = Vec::new();
        let mut types = Vec::new();
        let mut start = Vec::new();
        for p in &c.inputs {
            let (p, t) = match p {
                syn::Pat::Type(t) => {
                    if matches!(&*t.ty, syn::Type::Reference(r) if r.mutability.is_some()) {
                        self.lang("closures that change what they are given", p.span());
                    }
                    (&*t.pat, self.ts.ty(&self.at, self.me.as_ref(), &t.ty))
                }
                p => (p, self.known.get(&key(p.span())).cloned().unwrap_or(Ty::Unknown)),
            };
            self.needs(&t, p.span());
            match strip(p) {
                syn::Pat::Ident(i) => {
                    let k = self.name(&i.ident, t.clone());
                    if i.mutability.is_some() {
                        start.push(format!("var {k} = {k};"));
                    }
                    names.push(k);
                }
                q => {
                    let k = self.new_name();
                    names.push(k.clone());
                    start.extend(self.bind(q, X::new(k, t.clone())));
                }
            }
            types.push(t);
        }
        let mut ret = match &c.output {
            syn::ReturnType::Default => self.known.get(&(at.0, at.1 + 100_000)).cloned().unwrap_or(Ty::Unknown),
            syn::ReturnType::Type(_, t) => self.ts.ty(&self.at, self.me.as_ref(), t),
        };
        let old = std::mem::replace(&mut self.ret, ret.clone());
        let pre = self.pre.take();
        self.inner += 1;
        let w = ret.clone();
        let want = (ret != Ty::Unknown).then_some(&w);
        let x = match &*c.body {
            syn::Expr::Block(b) => {
                let (s, t) = self.block_with(&b.block, want, start);
                X::new(s, t)
            }
            e => {
                let x = self.e(e, want);
                if start.is_empty() { x } else { X::new(format!("{{\n{}\n{}\n}}", start.join("\n"), x.s), x.t) }
            }
        };
        self.inner -= 1;
        self.pre = pre;
        self.ret = old;
        self.scope.pop();
        ret.learn(&x.t);
        self.put(&n.to_string(), Local { kin: if self.taken.contains(&n.to_string()) { format!("{n}_") } else { n.to_string() }, ty: Ty::Fn(types, Box::new(ret)), key: (at.0, at.1 + 200_000) });
        // parameters found out later are kept under the places of the parameters
        self.known.entry((at.0, at.1 + 300_000)).or_insert(Ty::Tuple(c.inputs.iter().map(|p| Ty::Vec(Some(key(p.span()).0), key(p.span()).1)).collect()));
        let k = self.find(&n.to_string()).unwrap().kin.clone();
        // an assignment is not an expression
        let body = if matches!(x.t, Ty::Unit) && !x.s.starts_with('{') { format!("{{ {}; }}", x.s.trim_end_matches(';')) } else { x.s };
        out.push(format!("let {k} = |{}| {body};", names.join(", ")));
    }

    /// Names for the parts of a value, for a pattern that always fits
    pub fn bind(&mut self, p: &syn::Pat, x: X) -> Vec<String> {
        match strip(p) {
            syn::Pat::Wild(_) => vec![format!("let _ = {};", x.s)],
            syn::Pat::Type(t) => {
                let ty = self.ts.ty(&self.at, self.me.as_ref(), &t.ty);
                self.bind(&t.pat, X { t: if ty == Ty::Unknown { x.t.clone() } else { ty }, ..x })
            }
            syn::Pat::Ident(n) if n.subpat.is_none() => {
                let mut t = x.t.clone();
                if let Some(k) = self.known.get(&key(n.ident.span())) {
                    t.learn(&k.clone());
                }
                let say = if t.known() && t.told() && (x.s.starts_with(['[', '{', '(']) || x.s.starts_with("if ")) || t.known() && x.s.starts_with('[') && !x.s.starts_with("[for") && matches!(t, Ty::List(_)) { format!(": {}", self.say(&t)) } else { String::new() };
                let k = self.name(&n.ident, t);
                vec![format!("{} {k}{say} = {};", if n.mutability.is_some() { "var" } else { "let" }, x.s)]
            }
            syn::Pat::Slice(v) if matches!(&x.t, Ty::Arr(_, n) if *n == v.elems.len()) => {
                let (k, i) = (self.new_name(), x.t.item().unwrap().clone());
                let say = self.say(&x.t);
                let mut o = vec![format!("let {k}: {say} = {};", x.s)];
                for (n, p) in v.elems.iter().enumerate() {
                    if !matches!(strip(p), syn::Pat::Wild(_)) {
                        o.extend(self.bind(p, X::new(format!("{k}[{n}]"), i.clone())));
                    }
                }
                o
            }
            q => {
                let mut muts = Vec::new();
                match self.names(q, &x.t, &mut muts) {
                    Some(s) => {
                        let t = self.names_ty(q);
                        let bare = x.s.contains("[]") || x.s.contains("None") || t.told() && x.s.starts_with('(');
                        let say = if bare && t.known() { format!(": {}", self.say(&t)) } else { String::new() };
                        vec![format!("{} {s}{say} = {};", if muts.is_empty() { "let" } else { "var" }, x.s)]
                    }
                    None => {
                        self.own("this pattern", p.span());
                        Vec::new()
                    }
                }
            }
        }
    }
    fn names_ty(&self, p: &syn::Pat) -> Ty {
        match strip(p) {
            syn::Pat::Ident(n) => self.find(&n.ident.to_string()).map_or(Ty::Unknown, |l| l.ty.clone()),
            syn::Pat::Tuple(v) => Ty::Tuple(v.elems.iter().map(|p| self.names_ty(p)).collect()),
            syn::Pat::Slice(v) => Ty::Vec(None, v.elems.len()),
            _ => Ty::Unknown,
        }
    }
    /// A pattern of names and tuples of names
    pub fn names(&mut self, p: &syn::Pat, t: &Ty, muts: &mut Vec<String>) -> Option<String> {
        Some(match strip(p) {
            syn::Pat::Wild(_) => "_".into(),
            syn::Pat::Ident(n) if n.subpat.is_none() => {
                let k = self.name(&n.ident, t.clone());
                if n.mutability.is_some() {
                    muts.push(k.clone());
                }
                k
            }
            syn::Pat::Tuple(v) => {
                let of = |k: usize| match t {
                    Ty::Tuple(t) => t.get(k).cloned().unwrap_or(Ty::Unknown),
                    _ => Ty::Unknown,
                };
                if v.elems.iter().any(|p| matches!(p, syn::Pat::Rest(_))) {
                    return None;
                }
                let s = v.elems.iter().enumerate().map(|(k, p)| self.names(p, &of(k), muts)).collect::<Option<Vec<_>>>()?;
                format!("({})", s.join(", "))
            }
            syn::Pat::Slice(v) if matches!(t, Ty::Vec(..)) => {
                let s = v.elems.iter().map(|p| self.names(p, &Ty::F32, muts)).collect::<Option<Vec<_>>>()?;
                format!("[{}]", s.join(", "))
            }
            _ => return None,
        })
    }

    /// A pattern that may not fit
    pub fn pattern(&mut self, p: &syn::Pat, t: &Ty) -> String {
        match strip(p) {
            syn::Pat::Wild(_) => "_".into(),
            syn::Pat::Ident(n) => {
                if n.subpat.is_some() {
                    return self.gap("name @ pattern", p.span()).s;
                }
                if n.ident == "None" {
                    return "None".into();
                }
                if n.mutability.is_some() {
                    return self.own("a pattern with mut", p.span()).s;
                }
                // a constant, or an alternative brought in with `use`
                if n.ident.to_string().starts_with(|c: char| c.is_uppercase()) {
                    let e: syn::Expr = syn::parse_quote!(#n);
                    return self.e(&e, Some(t)).s;
                }
                self.name(&n.ident, t.clone())
            }
            syn::Pat::Lit(syn::ExprLit { lit: syn::Lit::Char(c), .. }) if t.int() => (c.value() as u32).to_string(),
            syn::Pat::Lit(l) => {
                let x = self.e(&syn::Expr::Lit(l.clone()), Some(t));
                x.s
            }
            syn::Pat::Range(r) => {
                let s = |e: &Option<Box<syn::Expr>>, f: &mut Self| e.as_ref().map(|e| match &**e {
                    syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Char(c), .. }) => (c.value() as u32).to_string(),
                    e => f.e(e, Some(t)).s,
                }).unwrap_or_default();
                let (a, b) = (s(&r.start, self), s(&r.end, self));
                format!("{a}{}{b}", if matches!(r.limits, syn::RangeLimits::Closed(_)) { "..=" } else { ".." })
            }
            syn::Pat::Or(o) => o.cases.iter().map(|c| self.pattern(c, t)).collect::<Vec<_>>().join(" | "),
            syn::Pat::Tuple(v) => {
                let of = |k: usize| match t {
                    Ty::Tuple(t) => t.get(k).cloned().unwrap_or(Ty::Unknown),
                    _ => Ty::Unknown,
                };
                if v.elems.iter().any(|p| matches!(p, syn::Pat::Rest(_))) {
                    return self.own("a tuple pattern with ..", p.span()).s;
                }
                format!("({})", v.elems.iter().enumerate().map(|(k, p)| self.pattern(p, &of(k))).collect::<Vec<_>>().join(", "))
            }
            syn::Pat::TupleStruct(s) => {
                let n = s.path.segments.last().unwrap().ident.to_string();
                if n == "Some" && s.path.segments.len() == 1 {
                    let t = if let Ty::Opt(t) = t { (**t).clone() } else { Ty::Unknown };
                    return format!("Some({})", self.pattern(&s.elems[0], &t));
                }
                if (n == "Ok" || n == "Err") && s.path.segments.len() == 1 {
                    let t = match t {
                        Ty::Res(a, e) => if n == "Ok" { (**a).clone() } else { (**e).clone() },
                        _ => Ty::Unknown,
                    };
                    if t == Ty::Unit {
                        return format!("{n}(_)");
                    }
                    return format!("{n}({})", self.pattern(&s.elems[0], &t));
                }
                if let Some(k) = self.json_kind(&s.path) {
                    let t = match k {
                        "Num" if matches!(s.elems[0], syn::Pat::Wild(_) | syn::Pat::Rest(_)) => return "Json::Num(_) | Json::Int(_) | Json::U64(_)".into(),
                        "Bool" => Ty::Bool,
                        "Str" => Ty::Str,
                        "List" => Ty::List(Box::new(Ty::Json)),
                        "Map" => Ty::Map(Box::new(Ty::Str), Box::new(Ty::Json)),
                        _ => return self.own("a number of JSON on its own", p.span()).s,
                    };
                    return format!("Json::{k}({})", self.pattern(&s.elems[0], &t));
                }
                let Some((id, alt)) = self.alternative(&s.path) else {
                    return self.own("a pattern of a struct", p.span()).s;
                };
                let parts: Vec<String> = s.elems.iter().enumerate().map(|(k, p)| if matches!(p, syn::Pat::Rest(_)) { "..".into() } else {
                    let t = self.ts.field(id, &format!("{alt}.{k}")).unwrap_or(Ty::Unknown);
                    self.pattern(p, &t)
                }).collect();
                self.uses.insert(id);
                format!("{}::{alt}({})", name_of(id), parts.join(", "))
            }
            syn::Pat::Struct(s) => {
                let Some((id, alt)) = self.alternative(&s.path) else {
                    return self.own("a pattern of a struct", p.span()).s;
                };
                let mut parts: Vec<String> = Vec::new();
                for f in &s.fields {
                    let n = f.member.to_token_stream().to_string();
                    let t = self.ts.field(id, &format!("{alt}.{n}")).unwrap_or(Ty::Unknown);
                    let q = self.pattern(&f.pat, &t);
                    parts.push(if q == n { n } else { format!("{n}: {q}") });
                }
                if s.rest.is_some() {
                    parts.push("..".into());
                }
                self.uses.insert(id);
                format!("{}::{alt} {{ {} }}", name_of(id), parts.join(", "))
            }
            syn::Pat::Path(e) => self.e(&syn::Expr::Path(e.clone()), Some(t)).s,
            syn::Pat::Slice(_) => self.gap("list patterns", p.span()).s,
            _ => self.own("this pattern", p.span()).s,
        }
    }
    /// `Kind::Leaf`, `Self::Leaf`, or `Leaf` after `use Kind::*`
    fn alternative(&self, p: &syn::Path) -> Option<(Id, String)> {
        let v = segments(p);
        let (last, before) = v.split_last()?;
        let id = if before.is_empty() {
            // `use Kind::Leaf`, `use Kind::*`
            let s = self.ts.w.scopes.get(&self.at)?;
            let from = s.uses.get(last).map(|u| u[..u.len() - 1].to_vec()).into_iter().chain(s.globs.iter().cloned());
            from.filter(|u| !u.is_empty()).find_map(|u| self.ts.w.item(&self.at, &u, |w| matches!(w, What::Enum(_))))?
        } else if before == ["Self"] {
            let Ty::Shape(i) = self.ts.ty(&self.at, None, self.me.as_ref()?) else { return None };
            i
        } else {
            let p: syn::Path = syn::parse_str(&before.join("::")).ok()?;
            match self.ts.ty(&self.at, None, &syn::Type::Path(syn::TypePath { qself: None, path: p })) {
                Ty::Shape(i) => i,
                _ => return None,
            }
        };
        let What::Enum(e) = &self.ts.w.items[id].what else { return None };
        e.variants.iter().any(|v| v.ident == last.as_str()).then(|| (id, last.clone()))
    }

    /// The text of an empty value
    pub fn zero(&mut self, t: &Ty) -> Option<String> {
        Some(match t {
            Ty::Bool => "false".into(),
            Ty::Int(_) => "0".into(),
            Ty::F32 => "0.0".into(),
            Ty::F64 => "f64(0.0)".into(),
            Ty::Vec(_, n) => format!("[{}]", vec!["0.0"; *n].join(", ")),
            Ty::Str | Ty::Path => "\"\"".into(),
            Ty::Json => "Json::Null".into(),
            Ty::Map(..) => "map()".into(),
            Ty::Set(_) => "set()".into(),
            Ty::List(_) => "[]".into(),
            Ty::Arr(t, n) => format!("[{}; {n}]", self.zero(t)?),
            Ty::Opt(_) => "None".into(),
            Ty::Tuple(v) => format!("({})", v.iter().map(|t| self.zero(t)).collect::<Option<Vec<_>>>()?.join(", ")),
            _ => return None,
        })
    }
    /// `T::default()`
    pub fn default(&mut self, t: &Ty, s: Span) -> X {
        if let Ty::Shape(id) | Ty::Vec(Some(id), _) = t {
            if let Some(m) = self.ts.w.methods.get(&(*id, "default".into())).and_then(|v| v.first()) {
                self.uses.insert(*m);
                return X::new(format!("{}()", name_of(*m)), t.clone());
            }
            if let (Ty::Shape(_), What::Struct(_)) = (t, &self.ts.w.items[*id].what) {
                let mut v = Vec::new();
                for (n, f) in self.ts.fields(*id) {
                    v.push(format!("{}: {}", field(&n), self.default(&f, s).s));
                }
                let n = self.say(t);
                return X::new(format!("{n} {{ {} }}", v.join(", ")), t.clone());
            }
            if let What::Enum(e) = &self.ts.w.items[*id].what {
                if let Some(v) = e.variants.iter().find(|v| v.attrs.iter().any(|a| a.path().is_ident("default"))) {
                    let n = self.say(t);
                    return X::new(format!("{n}::{}", v.ident), t.clone());
                }
            }
        }
        match self.zero(t) {
            Some(z) => X::new(z, t.clone()),
            None => self.own("a default whose type is not known", s),
        }
    }

    // ---- expressions ----

    pub fn e(&mut self, x: &syn::Expr, want: Option<&Ty>) -> X {
        // small numbers that are computed from written ones need a conversion around them
        if let (Some(t), syn::Expr::Binary(_), true) = (want.filter(|t| t.narrow().is_some()), x, open_number(x)) {
            let v = self.e_(x, Some(&Ty::Int("usize")));
            return X::new(format!("{}({})", t.narrow().unwrap().0, v.s), t.clone());
        }
        let r = self.e_(x, want);
        if want.is_none() { self.tell(r) } else { r }
    }
    /// A value whose type nothing around it says: it gets a name with a type
    pub fn tell(&mut self, x: X) -> X {
        if !x.t.told() || !x.t.known() {
            return x;
        }
        if let (Some((n, _)), true) = (x.t.narrow(), x.s.chars().all(|c| c.is_ascii_digit() || c == '-')) {
            return X::new(format!("{n}({})", x.s), x.t);
        }
        if !(x.s.starts_with('[') || x.s.starts_with('(') && matches!(x.t, Ty::Tuple(_)) || x.s.starts_with("Some")) {
            return x;
        }
        let (k, say) = (self.new_name(), self.say(&x.t));
        X::new(format!("{{ let {k}: {say} = {}; {k} }}", x.s), x.t)
    }
    pub fn e_(&mut self, x: &syn::Expr, want: Option<&Ty>) -> X {
        use syn::Expr as S;
        match x {
            S::Lit(l) => self.lit(l, want),
            S::Paren(p) => {
                let x = self.e(&p.expr, want);
                X { s: x.s, t: x.t, p: x.p }
            }
            S::Group(p) => self.e(&p.expr, want),
            S::Reference(r) => {
                if r.mutability.is_some() {
                    self.lang("places kept in a value (&mut)", x.span());
                }
                self.e(&r.expr, want)
            }
            S::Unary(u) => match u.op {
                syn::UnOp::Deref(_) => self.e(&u.expr, want),
                syn::UnOp::Neg(_) => {
                    let a = self.e(&u.expr, want);
                    if let Ty::Shape(id) = a.t {
                        return self.operator(id, "neg", vec![a], x.span());
                    }
                    X { s: format!("-{}", a.at(UNARY)), t: a.t.clone(), p: UNARY }
                }
                syn::UnOp::Not(_) => {
                    let a = self.e(&u.expr, want);
                    match a.t {
                        Ty::Int(n @ ("u8" | "u16" | "u32")) => X::new(format!("bit_xor({}, {})", a.s, match n { "u8" => "0xff", "u16" => "0xffff", _ => "0xffffffff" }), a.t),
                        Ty::Int(_) => X::new(format!("bit_xor({}, -1)", a.s), a.t),
                        _ => X { s: format!("!{}", a.at(UNARY)), t: Ty::Bool, p: UNARY },
                    }
                }
                _ => self.own("this sign", x.span()),
            },
            S::Path(p) => self.path(p, want),
            S::Binary(b) => self.binary(b, want),
            S::Cast(c) => self.cast(c),
            S::Assign(a) => self.assign(a),
            S::Field(f) => self.field(f),
            S::Index(i) => self.index(i),
            S::Call(c) => self.call(c, want),
            S::MethodCall(m) => match self.place_of(x) {
                Some(x) => x,
                None => self.method(m, want),
            },
            S::Macro(m) => self.mac(&m.mac, want),
            S::Tuple(t) => {
                if t.elems.is_empty() {
                    return X::new("", Ty::Unit);
                }
                let v: Vec<X> = t.elems.iter().enumerate().map(|(k, e)| {
                    let w = if let Some(Ty::Tuple(t)) = want { t.get(k).cloned() } else { None };
                    let x = self.e(e, w.as_ref().filter(|t| **t != Ty::Unknown));
                    if let Some(w) = &w {
                        self.learn(e, w);
                    }
                    let s = listed(self, x.clone());
                    X { s, ..x }
                }).collect();
                X::new(format!("({})", v.iter().map(|x| x.s.clone()).collect::<Vec<_>>().join(", ")), Ty::Tuple(v.into_iter().map(|x| x.t).collect()))
            }
            S::Array(a) => self.array(a, want),
            S::Repeat(r) => {
                let w = want.and_then(Ty::item).cloned().filter(|t| *t != Ty::Unknown);
                let v = self.e(&r.expr, w.as_ref());
                if let Some(w) = &w {
                    self.learn(&r.expr, w);
                }
                let v = X { t: w.unwrap_or(v.t.clone()), ..v };
                match (self.ts.len(&self.at, self.me.as_ref(), &r.len, 0), &v.t) {
                    (Some(n @ (2 | 3)), Ty::F32) if !matches!(want, Some(Ty::List(_))) => X::new(format!("[{}]", vec![v.s; n].join(", ")), Ty::Vec(None, n)),
                    (Some(n @ 1..=65536), _) => {
                        let s = listed(self, v.clone());
                        X::new(format!("[{s}; {n}]"), Ty::Arr(Box::new(v.t), n))
                    }
                    _ => self.gap("arrays whose length is not a plain number", x.span()),
                }
            }
            S::Struct(s) => self.shape(s, want),
            S::If(i) => self.if_(i, want),
            S::Match(m) if m.arms.len() == 2 && is_lent(&m.expr) && m.arms.iter().all(|a| a.guard.is_none()) => {
                let some = |a: &&syn::Arm| matches!(strip(&a.pat), syn::Pat::TupleStruct(p) if p.path.is_ident("Some"));
                let (Some(a), Some(b)) = (m.arms.iter().find(some), m.arms.iter().find(|a| !some(a))) else { return self.own("this match", x.span()) };
                let (e, p, a, b) = (&m.expr, &a.pat, &a.body, &b.body);
                self.e(&syn::parse_quote!(if let #p = #e { #a } else { #b }), want)
            }
            S::Match(m) => {
                let on = self.e(&m.expr, None);
                let on = coded(on, m.arms.iter().map(|a| &a.pat));
                let mut t = Ty::Unknown;
                let mut o = format!("match {} {{\n", on.s);
                let pre = self.pre.take();
                // `A(x) | B(x)`: an arm for each
                let arms = m.arms.iter().flat_map(|a| match strip(&a.pat) {
                    syn::Pat::Or(o) if names_in(&a.pat) => o.cases.iter().map(|c| (c, a)).collect::<Vec<_>>(),
                    p => vec![(p, a)],
                });
                for (p, a) in arms {
                    self.scope.push(HashMap::new());
                    let p = self.pattern(p, &on.t);
                    let g = a.guard.as_ref().map(|g| format!(" if {}", self.e(&g.1, Some(&Ty::Bool)).s)).unwrap_or_default();
                    let w = want.cloned().or_else(|| t.known().then(|| t.clone()));
                    let b = self.arm(&a.body, w.as_ref());
                    if let Some(w) = want {
                        self.learn(&a.body, w);
                    }
                    if t == Ty::Unknown || t == Ty::Never || t == Ty::Int("open") && b.t != Ty::Never {
                        t = b.t.clone();
                    } else {
                        t.learn(&b.t);
                    }
                    o += &format!("{p}{g} => {}{}\n", b.s, if b.s.ends_with('}') && b.s.starts_with('{') { "" } else { "," });
                    self.scope.pop();
                }
                self.pre = pre;
                X::new(o + "}", t)
            }
            S::Block(b) if b.label.is_none() => {
                let (s, t) = self.block(&b.block, want);
                X::new(s, t)
            }
            S::Block(_) => self.gap("loop labels", x.span()),
            S::Unsafe(_) => self.gap("system calls", x.span()),
            S::Return(r) => {
                if self.inner > 0 {
                    // allowed inside a |x| expression only when it is a block of its own; the checker decides
                    if matches!(self.ret, Ty::Unknown) && !self.last {
                        return X::new("return", Ty::Never);
                    }
                }
                let ret = self.ret.clone();
                match &r.expr {
                    Some(e) => {
                        let v = self.e(e, Some(&ret));
                        self.learn(e, &ret);
                        let s = listed(self, v);
                        X::new(format!("return {s};"), Ty::Never)
                    }
                    None => X::new("return;", Ty::Never),
                }
            }
            S::Break(b) => {
                if b.label.is_some() {
                    return self.gap("loop labels", x.span());
                }
                if b.expr.is_some() {
                    return self.own("a loop that gives a value", x.span());
                }
                X::new("break;", Ty::Never)
            }
            S::Continue(c) => {
                if c.label.is_some() {
                    return self.gap("loop labels", x.span());
                }
                X::new("continue;", Ty::Never)
            }
            S::While(w) => {
                if w.label.is_some() {
                    self.lang("loop labels", x.span());
                }
                let pre = self.pre.take();
                self.scope.push(HashMap::new());
                let c = self.cond(&w.cond);
                let (b, _) = self.block(&w.body, None);
                self.scope.pop();
                self.pre = pre;
                if c.len() != 1 {
                    return self.own("while with several conditions and a pattern", x.span());
                }
                X::new(format!("while {} {b}", c[0]), Ty::Unit)
            }
            S::Loop(l) => {
                if l.label.is_some() {
                    self.lang("loop labels", x.span());
                }
                let (b, _) = self.block(&l.body, None);
                X::new(format!("loop {b}"), if b.contains("break;") { Ty::Unit } else { Ty::Never })
            }
            S::ForLoop(f) => self.for_(f),
            S::Range(_) => self.own("a range that is kept", x.span()),
            S::Closure(_) => self.own("a closure here", x.span()),
            S::Try(t) => {
                let w = want.filter(|t| t.known()).map(|t| match &self.ret {
                    Ty::Res(_, e) => Ty::Res(Box::new(t.clone()), e.clone()),
                    _ => Ty::Opt(Box::new(t.clone())),
                });
                let v = self.e(&t.expr, w.as_ref());
                match v.t.clone() {
                    // the type of what a closure gives is not written, so it leaves by hand
                    Ty::Opt(t) if self.inner > 0 && self.pre.is_some() => {
                        let n = self.new_name();
                        self.pre.as_mut().unwrap().push(format!("let Some({n}) = {} else {{ return None; }};", v.s));
                        X::new(n, *t)
                    }
                    Ty::Opt(t) => X::new(format!("{}?", v.at(ATOM)), *t),
                    Ty::Res(t, e) => {
                        let to = if let Ty::Res(_, e) = &self.ret { (**e).clone() } else { Ty::Unknown };
                        if *e == to || !e.known() || !to.known() {
                            return X::new(format!("{}?", v.at(ATOM)), *t);
                        }
                        let Ty::Shape(id) = to else { return self.own("an error that becomes another", x.span()) };
                        let k = self.new_name();
                        // `#[from]` of thiserror
                        if let What::Enum(w) = &self.ts.w.items[id].what {
                            let from = w.variants.iter().find(|v| v.fields.iter().any(|f| f.attrs.iter().any(|a| a.path().is_ident("from")) && self.ts.ty(&self.ts.w.items[id].at, None, &f.ty) == *e));
                            if let Some(w) = from {
                                let made = format!("{}::{}({k})", self.say(&Ty::Shape(id)), w.ident);
                                return X::new(format!("map_err({}, |{k}| {made})?", v.s), *t);
                            }
                        }
                        let made = self.operator(id, "from", vec![X::new(k.clone(), (*e).clone())], x.span());
                        X::new(format!("map_err({}, |{k}| {})?", v.s, made.s), *t)
                    }
                    Ty::No(f) => self.gap(&f, x.span()),
                    _ if !self.last => X::new("?", Ty::Unknown),
                    _ => self.own("? of a value whose type is not known", x.span()),
                }
            }
            S::Let(_) => self.own("let inside a condition", x.span()),
            S::Await(_) | S::Async(_) => self.gap("threads and shared state", x.span()),
            _ => self.own("this expression", x.span()),
        }
    }

    /// The body of an arm or of a closure: statements need a block
    pub fn arm(&mut self, e: &syn::Expr, want: Option<&Ty>) -> X {
        if let syn::Expr::Block(b) = e {
            if b.label.is_none() {
                let (s, t) = self.block(&b.block, want);
                return X::new(s, t);
            }
        }
        let old = self.pre.replace(Vec::new());
        let x = self.e(e, want);
        let v = std::mem::replace(&mut self.pre, old).unwrap();
        let s = listed(self, x.clone());
        if !v.is_empty() || s.is_empty() || s.ends_with(';') || matches!(e, syn::Expr::ForLoop(_) | syn::Expr::While(_)) {
            return X::new(format!("{{\n{}\n{}\n}}", v.join("\n"), s), x.t);
        }
        X { s, ..x }
    }

    pub fn number(&self, digits: &str) -> String {
        let d = digits.replace("e+", "e").replace("E+", "e").replace('E', "e");
        let (m, e) = d.split_once('e').map_or((d.as_str(), None), |(m, e)| (m, Some(e)));
        let m = m.strip_suffix('.').unwrap_or(m);
        match e {
            Some(e) => format!("{m}e{e}"),
            None if m.contains('.') => m.into(),
            None => format!("{m}.0"),
        }
    }
    fn lit(&mut self, l: &syn::ExprLit, want: Option<&Ty>) -> X {
        match &l.lit {
            syn::Lit::Bool(b) => X::new(b.value.to_string(), Ty::Bool),
            syn::Lit::Str(s) => X::new(format!("{:?}", s.value()), Ty::Str),
            syn::Lit::Float(f) => {
                let wide = f.suffix() == "f64" || f.suffix().is_empty() && (want == Some(&Ty::F64) || want.is_none_or(|t| !t.float()) && self.f64s);
                self.real(f.base10_digits(), wide)
            }
            syn::Lit::Int(i) => match i.suffix() {
                "f32" | "f64" => self.real(i.base10_digits(), i.suffix() == "f64"),
                "i8" | "i16" | "u128" | "i128" => self.gap("integers of 8, 16 and 128 bits with a sign", l.span()),
                s => {
                    let t = crate::types::INTS.iter().find(|n| **n == s).map(|n| Ty::Int(n)).or_else(|| want.filter(|t| t.int()).cloned()).unwrap_or(Ty::Int("open"));
                    // the upper half of the u64 has the same bits as the negative numbers
                    match i.base10_parse::<u64>() {
                        Ok(v) if i.to_string().starts_with("0x") && v <= i64::MAX as u64 => X::new(i.to_string().trim_end_matches(s).to_lowercase(), t),
                        Ok(v) if v == 1 << 63 => X::new("(-9223372036854775807 - 1)", t),
                        Ok(v) => X::new((v as i64).to_string(), t),
                        Err(_) => self.gap("integers of 8, 16 and 128 bits with a sign", l.span()),
                    }
                }
            },
            syn::Lit::Char(c) => X::new(format!("{:?}", c.value().to_string()), Ty::Char),
            syn::Lit::ByteStr(b) => match String::from_utf8(b.value()) {
                Ok(s) => X::new(format!("bytes({s:?})"), Ty::List(Box::new(Ty::Int("u8")))),
                Err(_) => self.own("bytes that are not text", l.span()),
            },
            syn::Lit::Byte(b) => X::new(b.value().to_string(), Ty::Int("u8")),
            _ => self.gap("text", l.span()),
        }
    }
    fn real(&mut self, d: &str, wide: bool) -> X {
        let n = self.number(d);
        if wide { X::new(format!("f64({n})"), Ty::F64) } else { X::new(n, Ty::F32) }
    }

    fn path(&mut self, p: &syn::ExprPath, want: Option<&Ty>) -> X {
        let v = segments(&p.path);
        if v.len() == 1 {
            if let Some(l) = self.find(&v[0]) {
                return X::new(l.kin.clone(), l.ty.clone());
            }
            if v[0] == "None" {
                return X::new("None", want.filter(|t| matches!(t, Ty::Opt(_))).cloned().unwrap_or(Ty::Opt(Box::new(Ty::Unknown))));
            }
        }
        if self.json_kind(&p.path) == Some("Null") {
            return X::new("Json::Null", Ty::Json);
        }
        if let Some((id, a)) = self.alternative(&p.path) {
            let t = Ty::Shape(id);
            for g in self.ts.gaps(id) {
                self.lang(&g, p.span());
            }
            return X::new(format!("{}::{a}", self.say(&t)), t);
        }
        if let Some(x) = constant(&v, self.f64s, want) {
            return x;
        }
        if let Some(id) = self.ts.w.item(&self.at, &v, |w| matches!(w, What::Const { .. } | What::Other("threads and shared state"))) {
            return self.const_(id, p.span());
        }
        // T::NAME
        if v.len() >= 2 {
            if let Some(o) = self.owner(&v[..v.len() - 1]) {
                if let Some(m) = self.ts.w.methods.get(&(o, v[v.len() - 1].clone())).and_then(|m| m.iter().find(|m| matches!(self.ts.w.items[**m].what, What::Const { .. }))) {
                    return self.const_(*m, p.span());
                }
            }
        }
        self.own(format!("the name {}", v.join("::")), p.span())
    }
    fn const_(&mut self, id: Id, s: Span) -> X {
        let i = &self.ts.w.items[id];
        let What::Const { ty, owner, .. } = &i.what else { return self.gap("threads and shared state", s) };
        let t = self.ts.ty(&i.at, owner.as_deref(), ty);
        self.needs(&t, s);
        self.uses.insert(id);
        X::new(name_of(id), t)
    }
    /// The item of the type that a path names
    pub fn owner(&self, v: &[String]) -> Option<Id> {
        let p: syn::Path = syn::parse_str(&v.join("::")).ok()?;
        match self.ts.ty(&self.at, self.me.as_ref(), &syn::Type::Path(syn::TypePath { qself: None, path: p })) {
            Ty::Shape(i) | Ty::Vec(Some(i), _) => Some(i),
            _ => None,
        }
    }

    fn operator(&mut self, id: Id, name: &str, v: Vec<X>, s: Span) -> X {
        let w = self.ts.w;
        let all = w.methods.get(&(id, name.to_string())).cloned().unwrap_or_default();
        let fit = |m: &Id| {
            let g = self.ts.sig(*m);
            g.params.len() == v.len() && g.params.iter().zip(&v).all(|(p, x)| p.ty == x.t || x.t == Ty::Unknown || x.t.int() && p.ty.int())
        };
        match all.iter().find(|m| fit(m)) {
            Some(m) => self.invoke_x(*m, v),
            None => self.own(format!("the operator {name} of a struct"), s),
        }
    }
    fn invoke_x(&mut self, m: Id, v: Vec<X>) -> X {
        self.uses.insert(m);
        let t = self.ts.sig(m).ret.clone();
        X::new(format!("{}({})", name_of(m), v.iter().map(|x| x.s.clone()).collect::<Vec<_>>().join(", ")), t)
    }

    fn binary(&mut self, b: &syn::ExprBinary, want: Option<&Ty>) -> X {
        use syn::BinOp as B;
        let (sym, p, set) = match b.op {
            B::Add(_) => ("+", 6, false),
            B::Sub(_) => ("-", 6, false),
            B::Mul(_) => ("*", 7, false),
            B::Div(_) => ("/", 7, false),
            B::Rem(_) => ("%", 7, false),
            B::And(_) => ("&&", 4, false),
            B::Or(_) => ("||", 3, false),
            B::Eq(_) => ("==", 5, false),
            B::Ne(_) => ("!=", 5, false),
            B::Lt(_) => ("<", 5, false),
            B::Le(_) => ("<=", 5, false),
            B::Gt(_) => (">", 5, false),
            B::Ge(_) => (">=", 5, false),
            B::BitXor(_) => ("bit_xor", 0, false),
            B::BitAnd(_) => ("bit_and", 0, false),
            B::BitOr(_) => ("bit_or", 0, false),
            B::Shl(_) => ("shl", 0, false),
            B::Shr(_) => ("shr", 0, false),
            B::AddAssign(_) => ("+", 6, true),
            B::SubAssign(_) => ("-", 6, true),
            B::MulAssign(_) => ("*", 7, true),
            B::DivAssign(_) => ("/", 7, true),
            B::RemAssign(_) => ("%", 7, true),
            B::BitXorAssign(_) => ("bit_xor", 0, true),
            B::BitAndAssign(_) => ("bit_and", 0, true),
            B::BitOrAssign(_) => ("bit_or", 0, true),
            B::ShlAssign(_) => ("shl", 0, true),
            B::ShrAssign(_) => ("shr", 0, true),
            _ => return self.own("this operator", b.span()),
        };
        let compare = p == 5;
        let logic = p == 3 || p == 4;
        let hint = if compare || set { None } else if logic { Some(&Ty::Bool) } else { want.filter(|t| t.float() || t.int()) };
        let (la, lb) = (open_number(&b.left), open_number(&b.right));
        // the side that says its type goes first
        let (l, r);
        if la && !lb {
            r = self.e(&b.right, hint);
            let w = if r.t.float() || r.t.int() { Some(r.t.clone()) } else if matches!(r.t, Ty::Vec(..)) { Some(Ty::F32) } else { hint.cloned() };
            l = self.e(&b.left, w.as_ref());
        } else {
            l = self.e(&b.left, hint);
            let w = if l.t.float() || l.t.int() && !matches!(sym, "shl" | "shr") { Some(l.t.clone()) } else if matches!(l.t, Ty::Vec(..)) && p == 7 { Some(Ty::F32) } else { Some(l.t.clone()).filter(|t| matches!(t, Ty::Opt(_) | Ty::Res(..) | Ty::Tuple(_)) && t.known()) };
            let old = if logic { self.pre.take() } else { None };
            r = self.e(&b.right, w.as_ref().or(hint));
            if logic {
                self.pre = old;
            }
        }
        if p >= 5 && (l.t.float() || l.t.int()) {
            self.learn(&b.right, &l.t.clone());
        }
        if p >= 5 && (r.t.float() || r.t.int()) && (r.t != Ty::F32 || p != 7) {
            self.learn(&b.left, &r.t.clone());
        }
        // some vectors are divided by multiplying with 1 / s, which rounds differently
        if let (Ty::Vec(Some(id), _), "/", true) = (&l.t, sym, !r.t.int()) {
            if self.ts.w.methods.contains_key(&(*id, "div".to_string())) {
                let (id, s) = (*id, l.s.clone());
                let x = self.operator(id, "div", vec![l, r], b.span());
                return if set { X::new(format!("{s} = {};", x.s), Ty::Unit) } else { x };
            }
        }
        if let Ty::Shape(id) = l.t {
            if !compare {
                let n = match sym { "+" => "add", "-" => "sub", "*" => "mul", "/" => "div", "%" => "rem", _ => "bitop" };
                let s = l.s.clone();
                let x = self.operator(id, n, vec![l, r], b.span());
                return if set { X::new(format!("{s} = {};", x.s), Ty::Unit) } else { x };
            }
            if !matches!(sym, "==" | "!=") {
                return self.own("ordering of structs", b.span());
            }
        }
        if let (Ty::Shape(id), false) = (&r.t, compare) {
            // f32 * Quat
            let _ = id;
            return self.own("the operator of a number and a struct", b.span());
        }
        // text + number is not there
        if compare && (l.t == Ty::Path || r.t == Ty::Path) {
            return self.own("comparing paths", b.span());
        }
        if (l.t == Ty::Str || r.t == Ty::Str) && !compare {
            if set {
                return X::new(format!("push(&mut {}, {})", l.s, r.s), Ty::Unit);
            }
            return X { s: format!("{} + {}", l.at(6), r.at(7)), t: Ty::Str, p: 6 };
        }
        if compare && matches!(l.t, Ty::List(_) | Ty::Tuple(_)) && !matches!(sym, "==" | "!=") {
            return self.own("ordering of lists or tuples", b.span());
        }
        if p == 0 {
            if l.t == Ty::Bool || r.t == Ty::Bool {
                // & and | of yes and no compute both sides, which only shows if one of them does something
                let s = match sym { "bit_and" => "&&", "bit_or" => "||", _ => "!=" };
                let q = match sym { "bit_and" => 4, "bit_or" => 3, _ => 5 };
                let t = format!("{} {s} {}", l.at(q + 1), r.at(q + 1));
                return if set { X::new(format!("{} = {t};", l.s), Ty::Unit) } else { X { s: t, t: Ty::Bool, p: q } };
            }
            // nothing else tells the size of a number that is shifted
            let first = if matches!(sym, "shl" | "shr") && l.s.chars().all(|c| c.is_ascii_digit()) && l.t.narrow().is_some() { format!("{}({})", self.say(&l.t), l.s) } else { l.s.clone() };
            let mut s = format!("{sym}({first}, {})", r.s);
            // a number with a sign keeps it when it is shifted
            if sym == "shr" && l.t.int() && !l.t.unsigned() {
                let (k, say) = (self.new_name(), self.say(&l.t));
                s = format!("{{ let {k}: {say} = {}; if {k} < 0 {{ bit_xor(shr(bit_xor({k}, -1), {}), -1) }} else {{ shr({k}, {}) }} }}", l.s, r.s, r.s);
            }
            return if set { X::new(format!("{} = {s};", l.s), Ty::Unit) } else { X::new(s, l.t) };
        }
        // int has a sign: the upper half of the u64 is halved first, and what that loses is put right
        if matches!(sym, "%" | "/") && !set && [&l.t, &r.t].contains(&&Ty::Int("u64")) && !l.s.chars().all(|c| c.is_ascii_digit()) {
            let (x, y, q, rest) = (self.new_name(), self.new_name(), self.new_name(), self.new_name());
            let last = if sym == "%" { format!("if {rest} >= {y} || {rest} < 0 {{ {rest} - {y} }} else {{ {rest} }}") } else { format!("if {rest} >= {y} || {rest} < 0 {{ {q} + 1 }} else {{ {q} }}") };
            return X::new(format!("{{ let {x} = {}; let {y} = {}; let {q} = shl(shr({x}, 1) / {y}, 1); let {rest} = {x} - {q} * {y}; {last} }}", l.s, r.s), Ty::Int("u64"));
        }
        // with a f64 at its side a decimal is read as f64 anyway
        let plain = |x: &X, open: bool, other: &X, other_open: bool| if open && !other_open && other.t == Ty::F64 { x.s.strip_prefix("f64(").and_then(|s| s.strip_suffix(')')).filter(|s| !s.contains(['(', ')'])).map_or(x.at(p + 1), String::from) } else { x.at(p + 1) };
        let ls = if la { plain(&l, la, &r, lb) } else { l.at(if compare { 6 } else { p }) };
        let rs = plain(&r, lb, &l, la);
        if set {
            if sym == "%" {
                return X::new(format!("{} = {} % {rs};", l.s, l.s), Ty::Unit);
            }
            return X::new(format!("{} {sym}= {};", l.s, if lb { rs } else { r.s }), Ty::Unit);
        }
        let t = if compare || logic {
            Ty::Bool
        } else {
            match (&l.t, &r.t) {
                (Ty::Vec(..), _) => l.t.clone(),
                (_, Ty::Vec(..)) => r.t.clone(),
                (Ty::Unknown | Ty::Int("open"), t) => t.clone(),
                (t, _) => t.clone(),
            }
        };
        if sym == "%" && t == Ty::F64 {
            return self.gap("% of f64", b.span());
        }
        X { s: format!("{ls} {sym} {rs}"), t, p }
    }

    fn cast(&mut self, c: &syn::ExprCast) -> X {
        let to = self.ts.ty(&self.at, self.me.as_ref(), &c.ty);
        self.needs(&to, c.span());
        // a decimal takes the type it is cast from by default, f64
        let x = if open_number(&c.expr) { self.e(&c.expr, Some(&to)) } else { self.e(&c.expr, None) };
        self.convert(x, &to, c.span())
    }
    pub fn convert(&mut self, x: X, to: &Ty, s: Span) -> X {
        let out = match (&x.t, to) {
            (Ty::F32, Ty::F32) | (Ty::F64, Ty::F64) => return x,
            (Ty::Int(a), Ty::Int(b)) => match to.narrow() {
                _ if a == b => return x,
                Some((n, _)) => format!("{n}({})", x.s),
                None if x.t.narrow().is_some() => format!("int({})", x.s),
                None => return X { t: to.clone(), ..x },
            },
            (Ty::Bool | Ty::F32 | Ty::F64, Ty::Int(_)) if to.narrow().is_some() => format!("{}({})", to.narrow().unwrap().0, x.s),
            (Ty::F64 | Ty::Int(_), Ty::F32) => format!("f32({})", x.s),
            (Ty::F32 | Ty::Int(_), Ty::F64) => format!("f64({})", x.s),
            (Ty::Char, Ty::Char) | (Ty::Str, Ty::Str) | (Ty::Path, Ty::Path) => return x,
            (Ty::Str, Ty::Path) => return X { t: Ty::Path, ..x },
            (Ty::Char, Ty::Str) => return X { t: Ty::Str, ..x },
            (Ty::Char, Ty::Int(_)) => match to.narrow() {
                Some((n, _)) => format!("{n}(code({}))", x.s),
                None => format!("code({})", x.s),
            },
            (Ty::Int("u8"), Ty::Char) => format!("char(int({}))", x.s),
            (Ty::Bool, Ty::Int(_)) => format!("int({})", x.s),
            // Rust stops at the smallest number
            (Ty::F32 | Ty::F64, Ty::Int(_)) if to.unsigned() => format!("max(int({}), 0)", x.s),
            (Ty::F32 | Ty::F64, Ty::Int(_)) => format!("int({})", x.s),
            (Ty::Shape(id), Ty::Int(_)) => {
                let What::Enum(e) = &self.ts.w.items[*id].what else { return self.own("this cast", s) };
                if e.variants.iter().any(|v| v.discriminant.is_some()) {
                    return self.own("an enum with numbers of its own", s);
                }
                format!("{}({})", to.narrow().map_or("int", |n| n.0), x.s)
            }
            (Ty::No(f), _) => {
                let f = f.clone();
                self.lang(&f, s);
                return X::new("?", to.clone());
            }
            (Ty::Unknown, _) if !self.last => return X::new(x.s, to.clone()),
            (Ty::Unknown, _) => {
                self.own("a cast of a value whose type is not known", s);
                return X::new("?", to.clone());
            }
            _ => {
                self.own("this cast", s);
                return X::new("?", to.clone());
            }
        };
        X::new(out, to.clone())
    }

    fn assign(&mut self, a: &syn::ExprAssign) -> X {
        if let syn::Expr::Tuple(t) = &*a.left {
            let r = self.e(&a.right, None);
            let n = self.new_name();
            let mut v = vec![format!("let {n} = {};", r.s)];
            for (k, e) in t.elems.iter().enumerate() {
                if matches!(e, syn::Expr::Infer(_)) {
                    continue;
                }
                let l = self.e(e, None);
                if let Ty::Tuple(t) = &r.t {
                    self.learn(e, &t[k].clone());
                }
                v.push(format!("{} = {n}.{k};", l.s));
            }
            let last = v.pop().unwrap();
            match &mut self.pre {
                Some(p) => p.extend(v),
                None => return X::new(format!("{{\n{}\n{last}\n}}", v.join("\n")), Ty::Unit),
            }
            return X::new(last, Ty::Unit);
        }
        if matches!(&*a.left, syn::Expr::Infer(_)) {
            let r = self.e(&a.right, None);
            return X::new(format!("let _ = {};", r.s), Ty::Unit);
        }
        let l = self.e(&a.left, None);
        let w = l.t.clone();
        let r = self.e(&a.right, Some(&w).filter(|t| **t != Ty::Unknown));
        self.learn(&a.left, &r.t.clone());
        if w.known() {
            self.learn(&a.right, &w);
        }
        X::new(format!("{} = {};", l.s, listed(self, X { t: if w.known() { w } else { r.t.clone() }, ..r })), Ty::Unit)
    }

    fn field(&mut self, f_: &syn::ExprField) -> X {
        let f = f_;
        let b = self.e(&f.base, None);
        let n = f.member.to_token_stream().to_string();
        let s = b.at(ATOM);
        // t.0.1 would be read as the number 0.1
        let s = if n.parse::<usize>().is_ok() && s.rsplit('.').next().is_some_and(|x| x.parse::<usize>().is_ok()) && s.contains('.') { format!("({s})") } else { s };
        let t = match &b.t {
            Ty::Shape(id) => {
                let id = *id;
                match self.ts.field(id, &n) {
                    Some(t) => {
                        return X::new(format!("{s}.{}", field(&n)), t);
                    }
                    None => return self.own(format!("the field {n}"), f.span()),
                }
            }
            Ty::Tuple(v) => v.get(n.parse::<usize>().unwrap_or(99)).cloned().unwrap_or(Ty::Unknown),
            Ty::Vec(..) => Ty::F32,
            Ty::No(f) => return self.gap(&f.clone(), f_.span()),
            _ => {
                if self.last {
                    self.own("a field of a value whose type is not known", f.span());
                }
                Ty::Unknown
            }
        };
        X::new(format!("{s}.{n}"), t)
    }

    fn index(&mut self, i: &syn::ExprIndex) -> X {
        let b = self.e(&i.expr, None);
        let s = b.at(ATOM);
        if let syn::Expr::Range(r) = &*i.index {
            let a = r.start.as_ref().map(|e| self.e(e, None).s).unwrap_or_default();
            let mut z = r.end.as_ref().map(|e| self.e(e, None)).map(|x| if matches!(r.limits, syn::RangeLimits::Closed(_)) { format!("{} + 1", x.at(6)) } else { x.s }).unwrap_or_default();
            if matches!(b.t, Ty::Vec(..)) {
                return self.own("a part of a vector as a list", i.span());
            }
            if let Ty::Arr(t, _) = b.t {
                return X::new(format!("{s}[{a}..{z}]"), Ty::List(t));
            }
            if a.is_empty() && z.is_empty() {
                return b;
            }
            if z.starts_with("..") {
                z.clear();
            }
            return X::new(format!("{s}[{a}..{z}]"), b.t);
        }
        let k = self.e(&i.index, if let Ty::Map(k, _) = &b.t { Some(&**k).filter(|k| k.known()) } else { None });
        let t = match &b.t {
            Ty::Map(_, t) => return X::new(format!("{s}[{}]", k.s), (**t).clone()),
            Ty::Json => return X::new(format!("{s}[{}]", k.s), Ty::Json),
            Ty::List(t) | Ty::Arr(t, _) => (**t).clone(),
            Ty::Vec(..) => Ty::F32,
            Ty::No(f) => return self.gap(&f.clone(), i.span()),
            Ty::Unknown => Ty::Unknown,
            Ty::Shape(_) => return self.gap("traits", i.span()),
            _ => return self.own("this index", i.span()),
        };
        if cut(&s).is_some() && k.s.chars().all(|c| c.is_alphanumeric() || "_.+* ".contains(c)) {
            return X::new(at_place(&s, &k.s), t);
        }
        X::new(format!("{s}[{}]", k.s), t)
    }

    fn array(&mut self, a: &syn::ExprArray, want: Option<&Ty>) -> X {
        let n = a.elems.len();
        let w = want.and_then(Ty::item).filter(|t| **t != Ty::Unknown).cloned();
        let x = self.as_list(a, w.as_ref().or(if matches!(want, Some(Ty::Vec(..))) { Some(&Ty::F32) } else { None }));
        let Ty::List(t) = x.t else { unreachable!() };
        if matches!(want, Some(Ty::List(_))) || n == 0 {
            return X::new(x.s, Ty::List(t));
        }
        if matches!(*t, Ty::F32) && (n == 2 || n == 3) {
            return X::new(x.s, Ty::Vec(None, n));
        }
        X::new(x.s, Ty::Arr(t, n))
    }
    /// The items of an array written in place, as a list
    pub fn as_list(&mut self, a: &syn::ExprArray, want: Option<&Ty>) -> X {
        let mut t = want.cloned().unwrap_or(Ty::Unknown);
        let v: Vec<X> = a.elems.iter().map(|e| {
            let w = t.clone();
            let x = self.e(e, (w != Ty::Unknown).then_some(&w));
            self.learn(e, &w);
            t.learn(&x.t);
            x
        }).collect();
        X::new(format!("[{}]", v.into_iter().map(|x| listed(self, x)).collect::<Vec<_>>().join(", ")), Ty::List(Box::new(t)))
    }

    fn shape(&mut self, s: &syn::ExprStruct, _want: Option<&Ty>) -> X {
        let (id, alt) = match self.alternative(&s.path) {
            Some((id, a)) => (id, Some(a)),
            None => match self.owner(&segments(&s.path)) {
                Some(id) => (id, None),
                None => return self.own(format!("the struct {}", segments(&s.path).join("::")), s.span()),
            },
        };
        let t = self.ts.named(id);
        self.needs(&t, s.span());
        let mut v = Vec::new();
        for f in &s.fields {
            let n = f.member.to_token_stream().to_string();
            let ft = self.ts.field(id, &alt.as_ref().map_or(n.clone(), |a| format!("{a}.{n}")));
            let x = self.e(&f.expr, ft.as_ref());
            if let Some(ft) = &ft {
                self.learn(&f.expr, ft);
            }
            v.push((n, x));
        }
        if let Ty::Vec(_, n) = t {
            if s.rest.is_some() || v.len() != n {
                return self.own("a vector filled from another", s.span());
            }
            v.sort_by(|a, b| a.0.cmp(&b.0));
            return X::new(format!("[{}]", v.iter().map(|x| x.1.s.clone()).collect::<Vec<_>>().join(", ")), t);
        }
        let mut parts: Vec<String> = v.into_iter().map(|(n, x)| {
            let n = field(&n);
            if n == x.s { n } else { format!("{n}: {}", x.s) }
        }).collect();
        if let Some(r) = &s.rest {
            let x = self.e(r, Some(&t));
            parts.push(format!("..{}", x.s));
        }
        let n = self.say(&t);
        X::new(format!("{n}{} {{ {} }}", alt.map(|a| format!("::{a}")).unwrap_or_default(), parts.join(", ")), t)
    }

    /// The conditions, in order. More than one if a pattern is among them
    fn cond(&mut self, c: &syn::Expr) -> Vec<String> {
        let mut flat = Vec::new();
        fn split<'b>(e: &'b syn::Expr, out: &mut Vec<&'b syn::Expr>) {
            match e {
                syn::Expr::Binary(b) if matches!(b.op, syn::BinOp::And(_)) => {
                    split(&b.left, out);
                    split(&b.right, out);
                }
                e => out.push(e),
            }
        }
        split(c, &mut flat);
        // `kind == Kind::Leaf {` would be read as a shape
        let ends = |s: String| if s.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().is_some_and(|l| s[..s.len() - l.len()].ends_with("::")) { format!("({s})") } else { s };
        if !flat.iter().any(|e| matches!(e, syn::Expr::Let(_))) {
            let s = self.e(c, Some(&Ty::Bool)).s;
            return vec![ends(s)];
        }
        let mut v: Vec<String> = Vec::new();
        let mut plain: Vec<String> = Vec::new();
        for e in flat {
            match e {
                syn::Expr::Let(l) => {
                    if !plain.is_empty() {
                        v.push(ends(std::mem::take(&mut plain).join(" && ")));
                    }
                    if let syn::Pat::TupleStruct(p) = strip(&l.pat) {
                        if let (true, syn::Pat::Ident(n), Some((there, x))) = (p.path.is_ident("Some"), strip(&p.elems[0]), if is_lent(&l.expr) { self.lent(&l.expr) } else { None }) {
                            self.put(&n.ident.to_string(), Local { kin: x.at(ATOM), ty: x.t, key: key(n.ident.span()) });
                            plain.push(there);
                            continue;
                        }
                    }
                    let x = self.e(&l.expr, None);
                    let p = self.pattern(&l.pat, &x.t);
                    v.push(format!("let {p} = {}", x.s));
                }
                e => plain.push(self.e(e, Some(&Ty::Bool)).at(5)),
            }
        }
        if !plain.is_empty() {
            v.push(ends(plain.join(" && ")));
        }
        v
    }

    fn if_(&mut self, i: &syn::ExprIf, want: Option<&Ty>) -> X {
        self.scope.push(HashMap::new());
        let c = self.cond(&i.cond);
        let pre = self.pre.take();
        let (a, mut t) = self.block(&i.then_branch, want);
        self.scope.pop();
        let mut o = String::new();
        for c in &c {
            o += &format!("if {c} {{\n");
        }
        // the block brings the last pair of brackets
        o.truncate(o.len() - 2);
        o += &a;
        let close = "\n}".repeat(c.len() - 1);
        let other = i.else_branch.as_ref().map(|(_, e)| match &**e {
            syn::Expr::If(e) => {
                let x = self.if_(e, want);
                (x.s, x.t)
            }
            syn::Expr::Block(b) => self.block(&b.block, want),
            _ => unreachable!(),
        });
        self.pre = pre;
        match other {
            None => {
                o += &close;
                t = Ty::Unit;
            }
            Some((b, u)) => {
                if c.len() > 1 {
                    if b.len() > 60 {
                        self.own("else after several conditions and a pattern", i.span());
                    }
                    // the short other side is written at every place that fails
                    for _ in 0..c.len() - 1 {
                        o += &format!(" else {b}\n}}");
                    }
                    o += &format!(" else {b}");
                } else {
                    o += &format!(" else {b}");
                }
                if matches!(t, Ty::Never | Ty::Unknown | Ty::Int("open")) && u != Ty::Never {
                    t = u;
                } else {
                    t.learn(&u);
                }
            }
        }
        X::new(o, t)
    }

    fn for_(&mut self, f: &syn::ExprForLoop) -> X {
        if f.label.is_some() {
            self.lang("loop labels", f.span());
        }
        let mut it = self.source(&f.expr);
        if !it.outer.is_empty() {
            self.scope.pop();
            return self.own("a loop over nested loops", f.span());
        }
        self.bind_item(&mut it, &f.pat);
        let pre = self.pre.take();
        let (v, x) = self.body(&f.body, None);
        self.pre = pre;
        self.scope.pop();
        it.pre.extend(v);
        if !x.s.is_empty() {
            it.pre.push(x.s);
        }
        X::new(format!("{}\n}}", it.open()), Ty::Unit)
    }

    // ---- calls ----

    /// An argument for a parameter
    pub fn arg(&mut self, e: &syn::Expr, ty: &Ty, inout: bool) -> String {
        if let Ty::Fn(p, r) = ty {
            return self.lambda(e, p, r);
        }
        if inout {
            let mut place = e;
            while let syn::Expr::Reference(syn::ExprReference { expr, .. }) | syn::Expr::Paren(syn::ExprParen { expr, .. }) | syn::Expr::Unary(syn::ExprUnary { op: syn::UnOp::Deref(_), expr, .. }) = place {
                place = expr;
            }
            if matches!(place, syn::Expr::Index(i) if matches!(&*i.index, syn::Expr::Range(_))) {
                return self.gap("lending a part of a list to change", e.span()).s;
            }
            if !matches!(place, syn::Expr::Path(_) | syn::Expr::Field(_) | syn::Expr::Index(_)) {
                if let Some(x) = self.place_of(place) {
                    return format!("&mut {}", x.s);
                }
                return self.own("lending something that has no place", e.span()).s;
            }
            let x = self.e(place, None);
            self.learn(place, ty);
            if matches!((&x.t, ty), (Ty::Arr(..) | Ty::Vec(..), Ty::List(_))) {
                return self.gap("lending an array to change as a list", e.span()).s;
            }
            return format!("&mut {}", x.s);
        }
        let x = self.e(e, Some(ty));
        self.learn(e, ty);
        let t = if x.t.known() { x.t.clone() } else { ty.clone() };
        let x = self.as_wanted(X { t, ..x }, ty);
        listed(self, x)
    }
    /// An array where a list is wanted
    pub fn as_wanted(&mut self, x: X, ty: &Ty) -> X {
        match (&x.t, ty) {
            (Ty::Arr(..), Ty::List(_)) if x.s.starts_with('[') => X { t: ty.clone(), ..x },
            (Ty::Arr(t, _), Ty::List(_)) => X::new(format!("{}[..]", x.at(ATOM)), Ty::List(t.clone())),
            (Ty::Vec(_, n), Ty::List(_)) if x.s.chars().all(|c| c.is_alphanumeric() || "_.\u{1}\u{2}".contains(c)) => X::new(format!("[{}]", (0..*n).map(|k| format!("{}[{k}]", x.s)).collect::<Vec<_>>().join(", ")), Ty::List(Box::new(Ty::F32))),
            _ => x,
        }
    }
    /// A closure or the name of a function, for a parameter of type `any`
    fn lambda(&mut self, e: &syn::Expr, p: &[Ty], r: &Ty) -> String {
        match e {
            syn::Expr::Reference(r2) => self.lambda(&r2.expr, p, r),
            syn::Expr::Closure(c) => {
                self.scope.push(HashMap::new());
                let mut names = Vec::new();
                let mut start = Vec::new();
                for (k, q) in c.inputs.iter().enumerate() {
                    let t = p.get(k).cloned().unwrap_or(Ty::Unknown);
                    let q = if let syn::Pat::Type(t) = q { &*t.pat } else { q };
                    match strip(q) {
                        syn::Pat::Ident(i) if i.mutability.is_none() => names.push(self.name(&i.ident, t)),
                        q => {
                            let k = self.new_name();
                            names.push(k.clone());
                            start.extend(self.bind(q, X::new(k, t)));
                        }
                    }
                }
                let old = std::mem::replace(&mut self.ret, r.clone());
                let pre = self.pre.take();
                self.inner += 1;
                let b = match &*c.body {
                    syn::Expr::Block(b) => self.block_with(&b.block, Some(r), start).0,
                    e => {
                        let x = self.e(e, Some(r));
                        if start.is_empty() && *r != Ty::Unit { x.s } else { format!("{{\n{}\n{}\n}}", start.join("\n"), x.s) }
                    }
                };
                self.inner -= 1;
                self.pre = pre;
                self.ret = old;
                self.scope.pop();
                format!("|{}| {b}", names.join(", "))
            }
            syn::Expr::Path(q) => {
                if let Some(l) = q.path.get_ident().and_then(|i| self.find(&i.to_string())) {
                    return l.kin.clone();
                }
                let names: Vec<String> = p.iter().map(|_| self.new_name()).collect();
                let v = names.iter().zip(p).map(|(n, t)| X::new(n.clone(), t.clone())).collect();
                let x = self.apply_path(q, v);
                format!("|{}| {}", names.join(", "), x.s)
            }
            _ => self.own("a closure that is made elsewhere", e.span()).s,
        }
    }
    /// Calls a named function on values that are already written
    pub fn apply_path(&mut self, q: &syn::ExprPath, v: Vec<X>) -> X {
        let n = segments(&q.path);
        if n.len() == 1 {
            if let Some(l) = self.find(&n[0]) {
                let t = if let Ty::Fn(_, r) = &l.ty { (**r).clone() } else { Ty::Unknown };
                return X::new(format!("{}({})", l.kin, v.iter().map(|x| x.s.clone()).collect::<Vec<_>>().join(", ")), t);
            }
            if n[0] == "Some" {
                return X::new(format!("Some({})", v[0].s), Ty::Opt(Box::new(v[0].t.clone())));
            }
            if n[0] == "Ok" || n[0] == "Err" {
                let t = Box::new(v[0].t.clone());
                return X::new(format!("{}({})", n[0], v[0].s), if n[0] == "Ok" { Ty::Res(t, Box::new(Ty::Unknown)) } else { Ty::Res(Box::new(Ty::Unknown), t) });
            }
        }
        if let Some(m) = self.function_named(&n) {
            if self.ts.sig(m).params.iter().any(|p| p.inout || matches!(p.ty, Ty::Fn(..))) {
                return self.own("this function as a value", q.span());
            }
            return self.invoke_x(m, v);
        }
        let last = n.last().unwrap().clone();
        // `.and_then(Value::as_f64)`
        if v.len() == 1 && last.contains("s_") && self.ts.w.outside(&self.at, &n[..n.len() - 1], "serde_json", "Value") {
            let name = q.path.segments.last().unwrap().ident.clone();
            return self.json_method(&syn::parse_quote!(x.#name()), v.into_iter().next().unwrap(), &last);
        }
        if n.len() == 2 && matches!(n[0].as_str(), "f32" | "f64" | "i32" | "u32" | "u8" | "u16" | "usize" | "i64" | "u64" | "Vec" | "Option" | "String" | "Clone" | "ToString" | "str" | "char" | "ToOwned" | "Into") {
            if last == "new" && n[0] == "String" {
                return X::new("\"\"", Ty::Str);
            }
            if last == "from" {
                let t = self.ts.ty(&self.at, None, &syn::parse_str(&n[0]).unwrap());
                return self.convert(v[0].clone(), &t, q.span());
            }
            let mut v = v.into_iter();
            if last == "from_bits" && n[0] == "f32" {
                return X::new(format!("from_bits({})", v.next().unwrap().s), Ty::F32);
            }
            let Some(a) = v.next() else { return self.own(format!("the function {}", n.join("::")), q.span()) };
            return self.known_method(a, &last, v.collect(), None, q.span());
        }
        if let Some((id, a)) = self.alternative(&q.path) {
            let t = Ty::Shape(id);
            return X::new(format!("{}::{a}({})", self.say(&t), v.iter().map(|x| x.s.clone()).collect::<Vec<_>>().join(", ")), t);
        }
        self.own(format!("the function {}", n.join("::")), q.span())
    }
    /// The function that a path names: free, or of a type
    fn function_named(&self, n: &[String]) -> Option<Id> {
        if let Some(i) = self.ts.w.item(&self.at, n, |w| matches!(w, What::Fn(_))) {
            return Some(i);
        }
        if n.len() < 2 {
            return None;
        }
        let o = self.owner(&n[..n.len() - 1])?;
        self.ts.w.methods.get(&(o, n[n.len() - 1].clone()))?.iter().find(|m| matches!(self.ts.w.items[**m].what, What::Method { .. })).copied()
    }

    /// Calls a function of the program
    fn invoke(&mut self, m: Id, args: Vec<&syn::Expr>, s: Span) -> X {
        let g = self.ts.sig(m);
        if g.params.len() != args.len() {
            return self.own("a call with another number of arguments", s);
        }
        self.uses.insert(m);
        for x in &g.no {
            self.lang(x, s);
        }
        let v: Vec<String> = g.params.iter().zip(args).map(|(p, e)| self.arg(e, &p.ty, p.inout)).collect();
        X::new(format!("{}({})", name_of(m), v.join(", ")), g.ret.clone())
    }

    fn call(&mut self, c: &syn::ExprCall, want: Option<&Ty>) -> X {
        let syn::Expr::Path(p) = &*c.func else { return self.own("a call of an expression", c.span()) };
        let n = segments(&p.path);
        let last = n.last().unwrap().as_str();
        let args: Vec<&syn::Expr> = c.args.iter().collect();
        if n.len() == 1 {
            if let Some(l) = self.find(last).cloned() {
                let Ty::Fn(types, r) = &l.ty else { return self.own("a call of a value", c.span()) };
                let places = self.known.get(&(l.key.0, l.key.1.wrapping_sub(200_000).wrapping_add(300_000))).cloned();
                let v: Vec<String> = args.iter().enumerate().map(|(k, e)| {
                    let t = types.get(k).cloned().unwrap_or(Ty::Unknown);
                    let x = self.e(e, (t != Ty::Unknown).then_some(&t));
                    if let (false, true, Some(Ty::Tuple(p))) = (t.known(), x.t.known(), &places) {
                        if let Some(Ty::Vec(Some(a), b)) = p.get(k) {
                            self.grew |= self.known.insert((*a, *b), x.t.clone()).as_ref() != Some(&x.t);
                        }
                    }
                    // a closure takes the types that it is called with
                    let bare = x.s.trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) && t.narrow().is_some();
                    if bare { format!("{}({})", self.say(&t), x.s) } else { listed(self, x) }
                }).collect();
                return X::new(format!("{}({})", l.kin, v.join(", ")), (**r).clone());
            }
            match last {
                "Some" => {
                    let w = if let Some(Ty::Opt(t)) = want { Some((**t).clone()) } else { None };
                    let x = self.e(args[0], w.as_ref().filter(|t| **t != Ty::Unknown));
                    if let Some(w) = &w {
                        self.learn(args[0], w);
                    }
                    let mut t = x.t.clone();
                    if let Some(w) = &w {
                        t.learn(w);
                    }
                    return X::new(format!("Some({})", listed(self, X { t: t.clone(), ..x })), Ty::Opt(Box::new(t)));
                }
                "Ok" | "Err" => {
                    let (w, other) = match want {
                        Some(Ty::Res(t, e)) if last == "Ok" => ((**t).clone(), (**e).clone()),
                        Some(Ty::Res(t, e)) => ((**e).clone(), (**t).clone()),
                        _ => (Ty::Unknown, Ty::Unknown),
                    };
                    let mut x = self.e(args[0], (w != Ty::Unknown).then_some(&w));
                    if w == Ty::Str && x.t != Ty::Str && last == "Err" && self.last {
                        return self.own("a reason that is not a string", c.span());
                    }
                    self.learn(args[0], &w);
                    x.t.learn(&w);
                    let t = x.t.clone();
                    let s = if t == Ty::Unit {
                        if !x.s.is_empty() {
                            match &mut self.pre {
                                Some(p) => p.push(if x.s.ends_with([';', '}']) { x.s } else { format!("{};", x.s) }),
                                None => _ = self.own("a call without an answer inside Ok", c.span()),
                            }
                        }
                        "()".into()
                    } else {
                        listed(self, x)
                    };
                    let (t, other) = (Box::new(t), Box::new(other));
                    return X::new(format!("{last}({s})"), if last == "Ok" { Ty::Res(t, other) } else { Ty::Res(other, t) });
                }
                "Box" => return self.gap("Box, Rc, Cell", c.span()),
                _ => {}
            }
        }
        if let Some(m) = self.function_named(&n) {
            return self.invoke(m, args, c.span());
        }
        if let Some((id, a)) = self.alternative(&p.path) {
            let t = Ty::Shape(id);
            self.needs(&t, c.span());
            let v: Vec<String> = args.iter().enumerate().map(|(k, e)| {
                let f = self.ts.field(id, &format!("{a}.{k}")).unwrap_or(Ty::Unknown);
                self.arg(e, &f, false)
            }).collect();
            return X::new(format!("{}::{a}({})", self.say(&t), v.join(", ")), t);
        }
        // a struct whose fields have no names
        if let Some(id) = self.owner(&n) {
            let t = Ty::Shape(id);
            self.needs(&t, c.span());
            let v: Vec<String> = args.iter().enumerate().map(|(k, e)| {
                let f = self.ts.field(id, &k.to_string()).unwrap_or(Ty::Unknown);
                format!("{}: {}", field(&k.to_string()), self.arg(e, &f, false))
            }).collect();
            return X::new(format!("{} {{ {} }}", self.say(&t), v.join(", ")), t);
        }
        if n.len() < 2 {
            return self.own(format!("the function {last}"), c.span());
        }
        let ty = n[n.len() - 2].as_str();
        if let Some(x) = self.files_call(ty, last, c) {
            return x;
        }
        match (ty, last) {
            ("Vec", "new" | "with_capacity") => X::new("[]", want.filter(|t| matches!(t, Ty::List(_))).cloned().unwrap_or(Ty::List(Box::new(Ty::Unknown)))),
            ("String", "new" | "with_capacity") => X::new("\"\"", Ty::Str),
            ("String" | "str", "from" | "from_utf8" | "from_utf8_lossy") => {
                let x = self.e(args[0], None);
                match last {
                    "from" => X { t: Ty::Str, ..x },
                    "from_utf8" => X::new(format!("from_utf8({})", x.s), Ty::Res(Box::new(Ty::Str), Box::new(Ty::Str))),
                    _ => self.own("text from bytes that are not text", c.span()),
                }
            }
            ("String", _) if n.len() == 2 && args.len() == 1 => {
                let x = self.e(args[0], None);
                self.apply_path(p, vec![x])
            }
            ("HashMap" | "BTreeMap" | "FxHashMap", "new" | "with_capacity") => X::new("map()", want.filter(|t| matches!(t, Ty::Map(..))).cloned().unwrap_or(Ty::Map(Box::new(Ty::Unknown), Box::new(Ty::Unknown)))),
            ("HashSet" | "BTreeSet" | "FxHashSet", "new" | "with_capacity") => X::new("set()", want.filter(|t| matches!(t, Ty::Set(..))).cloned().unwrap_or(Ty::Set(Box::new(Ty::Unknown)))),
            ("HashMap" | "BTreeMap" | "HashSet" | "BTreeSet", "from" | "from_iter") => {
                let e = args[0];
                let w = match want {
                    Some(t @ (Ty::Map(..) | Ty::Set(_))) => t.clone(),
                    _ if ty.ends_with("Map") => Ty::Map(Box::new(Ty::Unknown), Box::new(Ty::Unknown)),
                    _ => Ty::Set(Box::new(Ty::Unknown)),
                };
                let it = match (e, &w) {
                    (syn::Expr::Array(a), Ty::Set(i)) => {
                        let x = self.as_list(a, Some(&**i).filter(|t| t.known()));
                        self.scope.push(HashMap::new());
                        It::of_list(x)
                    }
                    (syn::Expr::Array(a), Ty::Map(k, v)) => {
                        let t = Ty::Tuple(vec![(**k).clone(), (**v).clone()]);
                        let x = self.as_list(a, Some(&t).filter(|t| t.known()));
                        self.scope.push(HashMap::new());
                        It::of_list(x)
                    }
                    _ => self.source(e),
                };
                self.gathered(it, w)
            }
            (_, "Bool" | "String" | "Array" | "Object" | "from") if args.len() == 1 && (self.json_kind(&p.path).is_some() || last == "from" && self.ts.w.outside(&self.at, &n[..n.len() - 1], "serde_json", "Value")) => self.json_made(&p.path, args[0], c.span()),
            ("Map", "new" | "with_capacity") if self.ts.w.outside(&self.at, &n[..n.len() - 1], "serde_json", "Map") => X::new("map()", Ty::Map(Box::new(Ty::Str), Box::new(Ty::Json))),
            ("serde_json" | "toml", "from_str" | "to_string" | "to_string_pretty" | "from_slice" | "from_value" | "to_value" | "to_vec") => self.data_call(ty, last, c, want),
            ("char", "from") => {
                let x = self.e(args[0], Some(&Ty::Int("u8")));
                self.convert(x, &Ty::Char, c.span())
            }
            ("mem", "swap") => {
                let (a, b) = (self.arg(args[0], &Ty::Unknown, true), self.arg(args[1], &Ty::Unknown, true));
                let (a, b) = (a.trim_start_matches("&mut ").to_string(), b.trim_start_matches("&mut ").to_string());
                let k = self.new_name();
                X::new(format!("{{ let {k} = {a}; {a} = {b}; {b} = {k}; }}"), Ty::Unit)
            }
            ("mem", "take" | "replace") => {
                let syn::Expr::Reference(r) = args[0] else { return self.own("mem::take of a name", c.span()) };
                let x = self.e(&r.expr, None);
                let new = if last == "take" { self.zero(&x.t) } else { Some(self.e(args[1], Some(&x.t)).s) };
                let Some(new) = new else { return self.own("mem::take of this type", c.span()) };
                let k = self.new_name();
                X::new(format!("{{ let {k} = {}; {} = {new}; {k} }}", x.s, x.s), x.t)
            }
            ("array", "from_fn") => {
                let n = match want {
                    Some(Ty::Vec(_, n)) => *n,
                    Some(Ty::Arr(t, n)) => {
                        let k = self.new_name();
                        self.scope.push(HashMap::new());
                        let mut pre = Vec::new();
                        let x = self.apply(&mut pre, args[0], vec![X::new(k.clone(), Ty::Int("usize"))], (**t != Ty::Unknown).then_some(&**t));
                        self.scope.pop();
                        let l = listed(self, x.clone());
                        return X::new(format!("[for {k} in 0..{n} {{\n{}\n{l}\n}}]", pre.join("\n")), Ty::Arr(Box::new(x.t), *n));
                    }
                    _ if !self.last => return X::new("?", Ty::Unknown),
                    _ => return self.own("an array whose length is not known here", c.span()),
                };
                let f = self.lambda(args[0], &[Ty::Int("usize")], &Ty::F32);
                let k = self.new_name();
                X::new(format!("{{ let {k} = {f}; [{}] }}", (0..n).map(|i| format!("{k}({i})")).collect::<Vec<_>>().join(", ")), Ty::Vec(None, n))
            }
            ("Default", "default") => match want {
                Some(t) => self.default(&t.clone(), c.span()),
                None => self.own("a default whose type is not known", c.span()),
            },
            (_, "default") if args.is_empty() => {
                let p: syn::Path = syn::parse_str(&n[..n.len() - 1].join("::")).unwrap();
                let t = self.ts.ty(&self.at, self.me.as_ref(), &syn::Type::Path(syn::TypePath { qself: None, path: p }));
                self.needs(&t, c.span());
                self.default(&t, c.span())
            }
            ("f32" | "f64" | "usize" | "u32" | "i32" | "i64" | "u64" | "u8" | "u16" | "cmp" | "Vec" | "Option" | "ToString", _) => {
                let w = match ty { "f32" => Some(Ty::F32), "f64" => Some(Ty::F64), _ => None }.filter(|_| last != "from");
                let v: Vec<X> = args.iter().map(|e| self.e(e, w.as_ref())).collect();
                if ty == "cmp" {
                    let mut v = v.into_iter();
                    let a = v.next().unwrap();
                    return self.known_method(a, last, v.collect(), None, c.span());
                }
                self.apply_path(p, v)
            }
            ("i8" | "i16", _) => self.gap("integers of 8, 16 and 128 bits with a sign", c.span()),
            ("Arc", "new" | "clone" | "from") | ("Box", "new") if args.len() == 1 => self.e(args[0], want),
            ("Box" | "Rc" | "RefCell" | "Cell" | "Cow", _) => self.gap("Box, Rc, Cell", c.span()),
            ("HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap", _) => self.gap("maps", c.span()),
            ("Arc" | "Mutex" | "RwLock" | "thread" | "AtomicUsize" | "AtomicU64" | "AtomicU32" | "AtomicBool", _) => self.gap("threads and shared state", c.span()),
            ("fs" | "SystemTime", _) => self.own(format!("the function {}", n.join("::")), c.span()),
            ("Path" | "PathBuf" | "File" | "Instant" | "env" | "process", _) => self.gap("open files, processes, streams", c.span()),
            _ => self.own(format!("the function {}", n.join("::")), c.span()),
        }
    }

    fn method(&mut self, m: &syn::ExprMethodCall, want: Option<&Ty>) -> X {
        let n = m.method.to_string();
        let mut r = &*m.receiver;
        while let syn::Expr::Paren(p) = r {
            r = &p.expr;
        }
        if let (syn::Expr::Range(r), "contains") = (r, n.as_str()) {
            let x = self.e(&m.args[0], None);
            let (k, head) = if x.s.chars().all(|c| c.is_alphanumeric() || "_.[]".contains(c)) { (x.s.clone(), String::new()) } else { (self.new_name(), x.s.clone()) };
            let mut v = Vec::new();
            for (e, op) in [(&r.start, ">="), (&r.end, if matches!(r.limits, syn::RangeLimits::Closed(_)) { "<=" } else { "<" })] {
                if let Some(e) = e {
                    let y = self.e(e, Some(&x.t).filter(|t| t.float() || t.int()));
                    self.learn(&m.args[0], &y.t);
                    v.push(format!("{k} {op} {}", y.at(6)));
                }
            }
            let c = v.join(" && ");
            return if head.is_empty() { X { s: c, t: Ty::Bool, p: 4 } } else { X::new(format!("{{ let {k} = {head}; {c} }}"), Ty::Bool) };
        }
        if let Some(x) = self.since_1970(m) {
            return x;
        }
        if crate::iter::is_iter(&m.receiver) {
            return self.consume(m, want);
        }
        if crate::iter::is_iter(&syn::Expr::MethodCall(m.clone())) {
            return self.own("an iterator that is kept", m.span());
        }
        // `m.entry(k).or_default().push(x)`: the place gets a name for as long as the call is read
        if let syn::Expr::MethodCall(_) = r {
            if let Some(x) = self.place_of(r) {
                let id = syn::Ident::new("kin_place", r.span());
                let at = (key(r.span()).0, key(r.span()).1 + 400_000);
                let map = if let syn::Expr::MethodCall(f) = r { if let syn::Expr::MethodCall(f) = &*f.receiver { Some((*f.receiver).clone()) } else { None } } else { None };
                self.scope.push(HashMap::new());
                self.put("kin_place", Local { kin: x.at(ATOM), ty: x.t, key: at });
                let mut m = m.clone();
                m.receiver = Box::new(syn::parse_quote!(#id));
                let out = self.method(&m, want);
                let t = self.scope.pop().unwrap().remove("kin_place").unwrap().ty;
                if let Some(e) = map {
                    self.learn(&e, &Ty::Map(Box::new(Ty::Unknown), Box::new(t)));
                }
                return out;
            }
        }
        // what a number is decides itself only here: (0.5).max(x)
        let hint = if open_number(&m.receiver) { want.filter(|t| t.float()) } else { None };
        let a = match &*m.receiver {
            syn::Expr::Array(v) if matches!(n.as_str(), "contains" | "iter") => self.as_list(v, None),
            r => {
                // what `parse` and its like read is said behind them
                let res = |t: &Ty| Ty::Res(Box::new(t.clone()), Box::new(Ty::Unknown));
                let w = match (n.as_str(), want) {
                    ("map_err" | "context" | "with_context" | "or_else", Some(Ty::Res(t, _))) => Some(res(t)),
                    ("ok", Some(Ty::Opt(t))) => Some(res(t)),
                    ("unwrap" | "expect" | "unwrap_or" | "unwrap_or_default" | "unwrap_or_else", Some(t)) => Some(res(t)),
                    _ => None,
                };
                let reads = matches!(r, syn::Expr::MethodCall(m) if ["parse", "map_err", "context", "with_context", "ok"].contains(&m.method.to_string().as_str()) && m.turbofish.is_none()) || matches!(r, syn::Expr::Call(c) if matches!(&*c.func, syn::Expr::Path(p) if p.path.segments.last().unwrap().ident == "from_str" || p.path.segments.last().unwrap().ident == "from_value"));
                let w = match (w, n.as_str(), want, r) {
                    // `s.parse().ok().unwrap_or(0)`: an option
                    (Some(_), "unwrap" | "expect" | "unwrap_or" | "unwrap_or_default" | "unwrap_or_else", Some(t), syn::Expr::MethodCall(m)) if m.method == "ok" => Some(Ty::Opt(Box::new(t.clone()))),
                    (w, ..) => w,
                };
                self.e(r, hint.or(w.as_ref().filter(|_| reads)))
            }
        };
        self.called(m, a, want)
    }
    /// A method on a value that is already read
    pub fn called(&mut self, m: &syn::ExprMethodCall, a: X, want: Option<&Ty>) -> X {
        let n = m.method.to_string();
        // a method of the program
        if let Ty::Shape(id) | Ty::Vec(Some(id), _) = a.t {
            if let Some(f) = self.ts.w.methods.get(&(id, n.clone())).and_then(|v| v.iter().find(|m| matches!(self.ts.w.items[**m].what, What::Method { .. }))) {
                let f = *f;
                let g = self.ts.sig(f);
                if g.params.len() == m.args.len() + 1 {
                    self.uses.insert(f);
                    for x in &g.no {
                        self.lang(x, m.span());
                    }
                    let mut v = vec![if g.params[0].inout { self.arg(&m.receiver, &a.t, true) } else { a.s }];
                    v.extend(g.params[1..].iter().zip(&m.args).map(|(p, e)| self.arg(e, &p.ty, p.inout)));
                    return X::new(format!("{}({})", name_of(f), v.join(", ")), g.ret.clone());
                }
            }
        }
        // one that a trait asks for, or gives to all that have it
        if let Ty::Shape(id) = a.t {
            let of = if matches!(self.ts.w.items[id].what, What::Trait(_)) { vec![(id, id)] } else { self.ts.w.traits.get(&id).cloned().unwrap_or_default() };
            for (t, tie) in of {
                let Some(g) = self.ts.promise(t, &n).filter(|g| g.params.len() == m.args.len() + 1) else { continue };
                self.uses.extend([t, tie]);
                let r = if g.params[0].inout { self.arg(&m.receiver, &a.t, true).trim_start_matches("&mut ").to_string() } else { a.at(ATOM) };
                let v: Vec<String> = g.params[1..].iter().zip(&m.args).map(|(p, e)| self.arg(e, &p.ty, p.inout)).collect();
                return X::new(format!("{r}.{n}({})", v.join(", ")), g.ret.clone());
            }
        }
        crate::method::method(self, m, a, want)
    }

    pub fn mac(&mut self, m: &syn::Macro, want: Option<&Ty>) -> X {
        use syn::punctuated::Punctuated;
        use syn::{Expr, Token};
        let n = m.path.segments.last().unwrap().ident.to_string();
        let list = m.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated).map(|v| v.into_iter().collect::<Vec<_>>());
        match n.as_str() {
            "vec" => {
                let w = if let Some(Ty::List(t)) = want { (**t).clone() } else { Ty::Unknown };
                if let Ok(v) = list {
                    let mut t = w;
                    let v: Vec<X> = v.iter().map(|e| {
                        let k = t.clone();
                        let x = self.e(e, (k != Ty::Unknown).then_some(&k));
                        t.learn(&x.t);
                        self.learn(e, &t.clone());
                        x
                    }).collect();
                    return X::new(format!("[{}]", v.into_iter().map(|x| listed(self, x)).collect::<Vec<_>>().join(", ")), Ty::List(Box::new(t)));
                }
                let r = m.parse_body_with(|s: syn::parse::ParseStream| Ok((s.parse::<Expr>()?, s.parse::<Token![;]>()?, s.parse::<Expr>()?)));
                let Ok((v, _, n)) = r else { return self.own("this vec!", m.span()) };
                let mut x = self.e(&v, (w != Ty::Unknown).then_some(&w));
                x.t.learn(&w);
                let n = self.e(&n, None);
                let s = listed(self, x.clone());
                X::new(format!("[{s}; {}]", n.s), Ty::List(Box::new(x.t)))
            }
            "assert" | "debug_assert" => {
                let Ok(v) = list else { return self.own("this assert!", m.span()) };
                let x = self.e(&v[0], Some(&Ty::Bool));
                X::new(format!("must {};", x.s), Ty::Unit)
            }
            "assert_eq" | "debug_assert_eq" | "assert_ne" | "debug_assert_ne" => {
                let Ok(v) = list else { return self.own("this assert!", m.span()) };
                let a = self.e(&v[0], None);
                let b = self.e(&v[1], Some(&a.t));
                X::new(format!("must {} {} {};", a.at(6), if n.ends_with("eq") { "==" } else { "!=" }, b.at(6)), Ty::Unit)
            }
            "panic" | "unreachable" | "todo" | "unimplemented" => {
                if let Some(w) = want.filter(|t| **t != Ty::Unit) {
                    if let Some(z) = self.zero(w) {
                        return X::new(format!("{{ must false; {z} }}"), w.clone());
                    }
                    return self.gap("stopping where a value is needed (panic!)", m.span());
                }
                X::new("must false;", Ty::Unit)
            }
            "matches" => {
                let r = m.parse_body_with(|s: syn::parse::ParseStream| {
                    let e: Expr = s.parse()?;
                    s.parse::<Token![,]>()?;
                    let p = syn::Pat::parse_multi_with_leading_vert(s)?;
                    let g = if s.peek(Token![if]) { s.parse::<Token![if]>()?; Some(s.parse::<Expr>()?) } else { None };
                    s.parse::<Option<Token![,]>>()?;
                    Ok((e, p, g))
                });
                let Ok((e, p, g)) = r else { return self.own("this matches!", m.span()) };
                let x = coded(self.e(&e, None), [&p].into_iter());
                self.scope.push(HashMap::new());
                let q = self.pattern(&p, &x.t);
                let g = g.map(|g| self.e(&g, Some(&Ty::Bool)).s);
                self.scope.pop();
                match g {
                    None => X::new(format!("matches!({}, {q})", x.s), Ty::Bool),
                    Some(g) => X::new(format!("match {} {{ {q} if {g} => true, _ => false, }}", x.s), Ty::Bool),
                }
            }
            "json" => self.json_text(m),
            "format" | "anyhow" | "eyre" => self.written(m.tokens.clone(), m.span()),
            "write" | "writeln" => {
                let r = m.parse_body_with(|s: syn::parse::ParseStream| {
                    let e: Expr = s.parse()?;
                    s.parse::<Option<Token![,]>>()?;
                    Ok((e, s.parse::<proc_macro2::TokenStream>()?))
                });
                let Ok((to, rest)) = r else { return self.own("this write!", m.span()) };
                let to = if let Expr::Reference(r) = to { *r.expr } else { to };
                let t = self.e(&to, None).t;
                if t != Ty::Str {
                    return if self.last { self.gap("open files, processes, streams", m.span()) } else { X::new("?", Ty::Unknown) };
                }
                let p = self.arg(&to, &Ty::Str, true);
                let mut x = if rest.is_empty() { X::new("\"\"", Ty::Str) } else { self.written(rest, m.span()) };
                if n == "writeln" {
                    // the text is the first thing in it
                    let at = x.s.find('"').map(|a| a + 1);
                    let end = at.and_then(|a| { let mut e = a; let b = x.s.as_bytes(); while e < b.len() && b[e] != b'"' { e += if b[e] == b'\\' { 2 } else { 1 }; } (e < b.len()).then_some(e) });
                    match end {
                        Some(e) => x.s.insert_str(e, "\\n"),
                        None => return X::new("?", Ty::Unknown),
                    }
                }
                let k = self.new_name();
                match &mut self.pre {
                    Some(v) => v.push(format!("push({p}, {});", x.s)),
                    None => return self.own("write! inside an expression", m.span()),
                }
                let ok = Ty::Res(Box::new(Ty::Unit), Box::new(Ty::Str));
                X::new(format!("{{ let {k}: ()! = Ok(()); {k} }}"), ok)
            }
            "concat" | "stringify" => self.own("text put together by a macro", m.span()),
            "println" | "eprintln" | "print" | "eprint" | "dbg" => self.gap("printing", m.span()),
            "bail" => {
                let x = self.written(m.tokens.clone(), m.span());
                X::new(format!("return Err({});", x.s), Ty::Never)
            }
            "ensure" => {
                let r = m.parse_body_with(|s: syn::parse::ParseStream| {
                    let e: Expr = s.parse()?;
                    s.parse::<Option<Token![,]>>()?;
                    Ok((e, s.parse::<proc_macro2::TokenStream>()?))
                });
                let Ok((c, rest)) = r else { return self.own("this ensure!", m.span()) };
                if rest.is_empty() {
                    return self.own("ensure! without words", m.span());
                }
                let c = self.e(&c, Some(&Ty::Bool)).s;
                let old = self.pre.replace(Vec::new());
                let x = self.written(rest, m.span());
                let v = std::mem::replace(&mut self.pre, old).unwrap();
                X::new(format!("if !({c}) {{\n{}\nreturn Err({}); }}", v.join("\n"), x.s), Ty::Unit)
            }
            "include_str" | "include_bytes" | "env" | "option_env" => self.gap("open files, processes, streams", m.span()),
            _ => {
                let made = self.ts.w.rules[self.ts.w.items[self.id].file].unfold(&n, m.tokens.clone());
                match made.and_then(|t| syn::parse2::<Expr>(t).ok()) {
                    Some(e) => self.e(&e, want),
                    None => self.gap("own macros", m.span()),
                }
            }
        }
    }

    pub fn source(&mut self, e: &syn::Expr) -> It {
        crate::iter::source(self, e)
    }
}

/// Ranges of characters are ranges of their numbers
fn coded<'a>(x: X, p: impl Iterator<Item = &'a syn::Pat>) -> X {
    struct R(bool);
    impl<'a> syn::visit::Visit<'a> for R {
        fn visit_expr_range(&mut self, _: &'a syn::ExprRange) {
            self.0 = true;
        }
    }
    let mut r = R(false);
    p.for_each(|p| syn::visit::Visit::visit_pat(&mut r, p));
    if x.t == Ty::Char && r.0 { X::new(format!("code({})", x.s), Ty::Int("i64")) } else { x }
}

/// `m.get_mut(&k)`, `xs.last_mut()`
fn is_lent(e: &syn::Expr) -> bool {
    matches!(e, syn::Expr::MethodCall(m) if ["get_mut", "last_mut", "first_mut"].contains(&m.method.to_string().as_str()) || m.method == "find" && matches!(&*m.receiver, syn::Expr::MethodCall(r) if r.method == "iter_mut"))
}

/// Finds out whether an expression reads a place through something that may move
struct Moves(bool);
impl<'a> syn::visit::Visit<'a> for Moves {
    fn visit_expr_call(&mut self, _: &'a syn::ExprCall) {
        self.0 = true;
    }
    fn visit_expr_method_call(&mut self, _: &'a syn::ExprMethodCall) {
        self.0 = true;
    }
}

/// Fields without names: `.0` of a struct
pub fn field(n: &str) -> String {
    if n.starts_with(|c: char| c.is_ascii_digit()) { format!("f{n}") } else { n.strip_prefix("r#").map_or(n.into(), |n| format!("{n}_")) }
}

/// Whether a pattern gives names to parts
fn names_in(p: &syn::Pat) -> bool {
    struct N(bool);
    impl<'a> syn::visit::Visit<'a> for N {
        fn visit_pat_ident(&mut self, i: &'a syn::PatIdent) {
            self.0 |= i.ident.to_string().starts_with(|c: char| c.is_lowercase() || c == '_');
        }
    }
    let mut n = N(false);
    syn::visit::Visit::visit_pat(&mut n, p);
    n.0
}

/// `xs[a..b]` as `xs`, `a` and `b`
pub fn cut(s: &str) -> Option<(&str, &str, &str)> {
    let t = s.strip_suffix(']')?;
    let mut deep = 0;
    let open = t.char_indices().rev().find(|(_, c)| {
        match c {
            ']' | ')' | '}' => deep += 1,
            '[' | '(' | '{' if deep > 0 => deep -= 1,
            '[' => return true,
            _ => {}
        }
        false
    })?.0;
    let mut deep = 0;
    let inside = &t[open + 1..];
    let dots = inside.char_indices().find(|(k, c)| {
        match c {
            '[' | '(' | '{' => deep += 1,
            ']' | ')' | '}' => deep -= 1,
            _ => {}
        }
        deep == 0 && inside[*k..].starts_with("..")
    })?.0;
    (open > 0 && !inside.contains("..=")).then(|| (&t[..open], &inside[..dots], &inside[dots + 2..]))
}
/// Item `k` of `xs[a..b]`, taken from `xs`
pub fn at_place(l: &str, k: &str) -> String {
    match cut(l) {
        Some((base, a, _)) => at_place(base, &if a.is_empty() || a == "0" { k.into() } else if k == "0" { a.into() } else { format!("{a} + {k}") }),
        None => format!("{l}[{k}]"),
    }
}

/// Without `&`, brackets and `ref`
pub fn strip(p: &syn::Pat) -> &syn::Pat {
    match p {
        syn::Pat::Reference(r) => strip(&r.pat),
        syn::Pat::Paren(r) => strip(&r.pat),
        p => p,
    }
}

/// `[1.0, 2.0]` is a v2. As a list it needs its type, which only a name can carry
pub fn listed(t: &mut Tx, x: X) -> String {
    let short = |s: &str| s.starts_with('[') && !s.starts_with("[for") && !s.contains(';');
    if let (Ty::List(i), true) = (&x.t, short(&x.s)) {
        if x.t.known() && !i.told() && (**i == Ty::F32 && matches!(top_commas(&x.s), 1 | 2)) {
            let (n, ty) = (t.new_name(), t.say(&x.t));
            return format!("{{ let {n}: {ty} = {}; {n} }}", x.s);
        }
    }
    x.s
}
fn top_commas(s: &str) -> usize {
    let (mut deep, mut n) = (0, 0);
    for c in s.chars() {
        match c {
            '(' | '[' | '{' => deep += 1,
            ')' | ']' | '}' => deep -= 1,
            ',' if deep == 1 => n += 1,
            _ => {}
        }
    }
    n
}

/// A number whose type comes from its surroundings
pub fn open_number(e: &syn::Expr) -> bool {
    match e {
        syn::Expr::Lit(l) => match &l.lit {
            syn::Lit::Float(f) => f.suffix().is_empty(),
            syn::Lit::Int(f) => f.suffix().is_empty(),
            _ => false,
        },
        syn::Expr::Unary(u) => matches!(u.op, syn::UnOp::Neg(_)) && open_number(&u.expr),
        syn::Expr::Paren(p) => open_number(&p.expr),
        syn::Expr::Binary(b) => open_number(&b.left) && open_number(&b.right),
        _ => false,
    }
}

fn constant(v: &[String], f64s: bool, want: Option<&Ty>) -> Option<X> {
    let last = v.last()?.as_str();
    let ty = v.iter().rev().skip(1).find_map(|x| match x.as_str() {
        "f32" => Some(Ty::F32),
        "f64" => Some(Ty::F64),
        "usize" | "u32" | "i32" | "i64" | "u64" | "isize" | "u8" | "u16" => crate::types::INTS.iter().find(|n| *n == x).map(|n| Ty::Int(n)),
        _ => None,
    });
    let ty = match ty {
        Some(t) => t,
        // brought in: `use std::f32::consts::PI`
        None if v.len() == 1 && matches!(last, "PI" | "TAU" | "SQRT_2" | "FRAC_PI_2" | "FRAC_PI_4" | "LN_2") => if want == Some(&Ty::F64) || f64s { Ty::F64 } else { Ty::F32 },
        _ => return None,
    };
    if let Ty::Int(n) = ty {
        let s = match (n, last) {
            ("u8", "MAX") => "255",
            ("u16", "MAX") => "65535",
            ("u32", "MAX") => "4294967295",
            ("i32", "MAX") => "2147483647",
            ("i32", "MIN") => "-2147483648",
            (_, "MAX") => "9223372036854775807",
            ("usize" | "u32" | "u64" | "u8" | "u16", "MIN") => "0",
            _ => return None,
        };
        return Some(X::new(s, ty));
    }
    use std::f64::consts as c;
    let k = match last {
        "PI" => c::PI,
        "TAU" => c::TAU,
        "SQRT_2" => c::SQRT_2,
        "FRAC_1_SQRT_2" => c::FRAC_1_SQRT_2,
        "FRAC_PI_2" => c::FRAC_PI_2,
        "FRAC_PI_3" => c::FRAC_PI_3,
        "FRAC_PI_4" => c::FRAC_PI_4,
        "FRAC_PI_6" => c::FRAC_PI_6,
        "FRAC_PI_8" => c::FRAC_PI_8,
        "FRAC_1_PI" => c::FRAC_1_PI,
        "FRAC_2_PI" => c::FRAC_2_PI,
        "LN_2" => c::LN_2,
        "LN_10" => c::LN_10,
        "E" => c::E,
        "INFINITY" => return Some(X::new(if ty == Ty::F32 { "INFINITY" } else { "f64(INFINITY)" }, ty)),
        "NEG_INFINITY" => return Some(X::new(if ty == Ty::F32 { "(-INFINITY)" } else { "f64(-INFINITY)" }, ty)),
        "NAN" => return Some(X::new(if ty == Ty::F32 { "(0.0 / 0.0)" } else { "f64(0.0 / 0.0)" }, ty)),
        "MAX" if ty == Ty::F32 => return Some(X::new("MAX", ty)),
        "MIN" if ty == Ty::F32 => return Some(X::new("(-MAX)", ty)),
        "MAX" => f64::MAX,
        "MIN" => f64::MIN,
        "EPSILON" => if ty == Ty::F32 { f32::EPSILON as f64 } else { f64::EPSILON },
        "MIN_POSITIVE" => if ty == Ty::F32 { f32::MIN_POSITIVE as f64 } else { f64::MIN_POSITIVE },
        _ => return None,
    };
    if ty == Ty::F32 {
        if matches!(last, "PI" | "TAU" | "SQRT_2" | "FRAC_PI_2") {
            return Some(X::new(last, ty));
        }
        return Some(X::new(format!("{:?}", k as f32), ty));
    }
    Some(X::new(format!("f64({k:?})"), ty))
}

/// Whether a name belongs to the language
pub fn taken(n: &str) -> bool {
    BUILTIN.contains(&n) || kinyras::text::OPS.iter().any(|o| o.name == n)
}
