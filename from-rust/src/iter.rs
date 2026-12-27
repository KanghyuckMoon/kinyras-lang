//! Chains of iterators become loops: `xs.iter().filter(|x| **x > 0.0).map(|x| x * 2.0).collect()` is
//! `[for x in xs { if !(x > 0.0) { continue; } x * 2.0 }]`.
use crate::translate::{ATOM, Local, Tx, X, key, listed, strip};
use crate::types::Ty;
use std::collections::HashMap;
use syn::spanned::Spanned;

const MAKERS: &[&str] = &["iter", "into_iter", "iter_mut", "par_iter", "into_par_iter", "par_iter_mut", "chunks", "chunks_exact", "windows", "par_chunks", "drain", "keys", "values", "into_keys", "into_values", "values_mut", "bytes", "chars", "lines", "split_whitespace", "split"];
const ADAPTERS: &[&str] = &["map", "filter", "filter_map", "flat_map", "flatten", "enumerate", "zip", "rev", "skip", "take", "step_by", "copied", "cloned", "take_while", "skip_while", "map_while", "chain", "by_ref", "into_iter", "iter", "peekable", "inspect", "cycle", "scan", "into_par_iter", "with_min_len", "fuse"];

pub fn is_iter(e: &syn::Expr) -> bool {
    match e {
        syn::Expr::Paren(p) => is_iter(&p.expr),
        syn::Expr::Range(_) => true,
        syn::Expr::MethodCall(m) => {
            let n = m.method.to_string();
            MAKERS.contains(&n.as_str()) || ADAPTERS.contains(&n.as_str()) && is_iter(&m.receiver)
        }
        _ => false,
    }
}

pub enum Head {
    List(String, Ty),
    /// from, to, with the end included
    Range(String, String, bool, Ty),
    Enumerate(String, Ty),
    Zip(String, Ty, String, Ty),
    /// The keys and the values of a map
    Pairs(String, Ty, Ty),
    /// The keys, or the values, of a map or a set
    Each(String, Ty),
}

/// A loop being written. It owns one scope of names, which whoever uses it takes away
pub struct It {
    pub par: bool,
    pub head: Head,
    /// The names after `for`. None while the item has none
    pub pat: Option<String>,
    /// Lines at the start of the body
    pub pre: Vec<String>,
    /// What a round gives, if it is no longer the item of the head
    pub item: Option<X>,
    /// Loops around this one, already opened
    pub outer: Vec<String>,
    /// The items are changed in place: the list
    pub lent: Option<String>,
}

impl It {
    /// Over the items of a list that is already written. The scope is opened by the caller
    pub fn of_list(x: X) -> It {
        It::new(Head::List(x.s, x.t))
    }
    fn new(head: Head) -> It {
        It { par: false, head, pat: None, pre: Vec::new(), item: None, outer: Vec::new(), lent: None }
    }
    pub fn over(&self) -> String {
        match &self.head {
            Head::List(s, _) => s.clone(),
            Head::Range(a, b, c, _) => format!("{a}{}{b}", if *c { "..=" } else { ".." }),
            Head::Enumerate(s, _) => format!("enumerate({s})"),
            Head::Zip(a, _, b, _) => format!("zip({a}, {b})"),
            Head::Pairs(s, ..) | Head::Each(s, _) => s.clone(),
        }
    }
    /// `for x in xs {` and the lines before the item
    pub fn open(&self) -> String {
        let mut s = format!("for {}{}{} in {} {{", if self.par { "par " } else { "" }, if self.lent.is_some() { "mut " } else { "" }, self.pat.as_deref().unwrap_or("_"), self.over());
        for l in &self.pre {
            s += "\n";
            s += l;
        }
        s
    }
    fn item_ty(&self) -> Ty {
        if let Some(x) = &self.item {
            return x.t.clone();
        }
        let of = |t: &Ty| t.item().cloned().unwrap_or(Ty::Unknown);
        match &self.head {
            Head::List(_, t) => of(t),
            Head::Range(.., t) => t.clone(),
            Head::Enumerate(_, t) => Ty::Tuple(vec![Ty::Int("usize"), of(t)]),
            Head::Zip(_, a, _, b) => Ty::Tuple(vec![of(a), of(b)]),
            Head::Pairs(_, k, v) => Ty::Tuple(vec![k.clone(), v.clone()]),
            Head::Each(_, t) => t.clone(),
        }
    }
}

/// Starts a loop. Opens a scope
pub fn source(t: &mut Tx, e: &syn::Expr) -> It {
    match e {
        syn::Expr::Paren(p) => source(t, &p.expr),
        syn::Expr::Reference(r) if !is_iter(&r.expr) => {
            let mut it = source(t, &r.expr);
            if r.mutability.is_some() {
                it.lent = Some(it.over());
            }
            it
        }
        syn::Expr::Range(r) => {
            let (Some(a), Some(b)) = (&r.start, &r.end) else {
                t.scope.push(HashMap::new());
                t.own("a range without an end", e.span());
                return It::new(Head::Range("0".into(), "0".into(), false, Ty::Int("usize")));
            };
            let (a, b) = (t.e(a, None), t.e(b, None));
            t.scope.push(HashMap::new());
            let ty = if crate::translate::open_number(r.start.as_ref().unwrap()) { b.t.clone() } else { a.t.clone() };
            if let (Some(_), Some((n, _))) = (Some(()), ty.narrow()) {
                // counted with an int
                let whole = |x: &X| if x.s.chars().all(|c| c.is_ascii_digit()) { x.s.clone() } else { format!("int({})", x.s) };
                let mut it = It::new(Head::Range(whole(&a), whole(&b), matches!(r.limits, syn::RangeLimits::Closed(_)), Ty::Int("usize")));
                let k = t.new_name();
                it.item = Some(X::new(format!("{n}({k})"), ty));
                it.pat = Some(k);
                return it;
            }
            It::new(Head::Range(a.at(6), b.at(6), matches!(r.limits, syn::RangeLimits::Closed(_)), if ty.int() { ty } else { Ty::Int("usize") }))
        }
        syn::Expr::MethodCall(m) if is_iter(e) => chain(t, m),
        e => {
            let x = match e {
                syn::Expr::Array(a) => t.as_list(a, None),
                e => t.e(e, None),
            };
            t.scope.push(HashMap::new());
            over(t, x, e)
        }
    }
}

fn over(t: &mut Tx, x: X, e: &syn::Expr) -> It {
    match &x.t {
        Ty::List(_) | Ty::Arr(..) => {
            let s = listed(t, x.clone());
            let x = if x.t.told() { t.tell(X { s, ..x }) } else { X { s, ..x } };
            It::new(Head::List(x.s, x.t))
        }
        Ty::Vec(_, n) => {
            let k = t.new_name();
            let mut it = It::new(Head::Range("0".into(), n.to_string(), false, Ty::Int("usize")));
            it.item = Some(X::new(format!("{}[{k}]", x.at(ATOM)), Ty::F32));
            it.pat = Some(k);
            it
        }
        Ty::Unknown => {
            if t.last {
                t.own("a loop over a value whose type is not known", e.span());
            }
            It::new(Head::List(x.s, Ty::List(Box::new(Ty::Unknown))))
        }
        Ty::Map(k, v) => It::new(Head::Pairs(x.s.clone(), (**k).clone(), (**v).clone())),
        Ty::Set(k) => It::new(Head::Each(x.s.clone(), (**k).clone())),
        Ty::Opt(_) => {
            t.own("a loop over an option", e.span());
            It::new(Head::List(x.s, Ty::List(Box::new(Ty::Unknown))))
        }
        _ => {
            if let Ty::No(f) = &x.t {
                t.lang(f, e.span());
            } else {
                t.own("a loop over this", e.span());
            }
            It::new(Head::List(x.s, Ty::List(Box::new(Ty::Unknown))))
        }
    }
}

fn chain(t: &mut Tx, m: &syn::ExprMethodCall) -> It {
    let n = m.method.to_string();
    let s = m.span();
    let arg = m.args.first();
    if !is_iter(&m.receiver) {
        match n.as_str() {
            "iter" | "into_iter" | "par_iter" | "into_par_iter" => {
                let mut it = source(t, &m.receiver);
                it.par = n.contains("par");
                return it;
            }
            "iter_mut" => {
                let mut it = source(t, &m.receiver);
                it.lent = Some(it.over());
                return it;
            }
            "chunks" | "chunks_exact" | "windows" => {
                let x = t.e(&m.receiver, None);
                let size = t.e(arg.unwrap(), None);
                t.scope.push(HashMap::new());
                let (k, l, z) = (t.new_name(), x.at(ATOM), size.at(8));
                let (rounds, item) = match n.as_str() {
                    "chunks" => (format!("(len({}) + {z} - 1) / {z}", x.s), format!("{l}[{k} * {z}..min(({k} + 1) * {z}, len({}))]", x.s)),
                    "chunks_exact" => (format!("len({}) / {z}", x.s), format!("{l}[{k} * {z}..({k} + 1) * {z}]")),
                    _ => (format!("max(len({}) - {z} + 1, 0)", x.s), format!("{l}[{k}..{k} + {z}]")),
                };
                let mut it = It::new(Head::Range("0".into(), rounds, false, Ty::Int("usize")));
                it.pat = Some(k);
                it.item = Some(X::new(item, x.t.item().map_or(Ty::Unknown, |t| Ty::List(Box::new(t.clone())))));
                return it;
            }
            "keys" | "values" | "into_keys" | "into_values" | "values_mut" | "bytes" | "chars" | "lines" | "split_whitespace" | "split" => {
                let x = t.e(&m.receiver, None);
                let r = match (&x.t, n.as_str()) {
                    (Ty::Map(k, v), "keys" | "into_keys") => It::new(Head::Each(format!("keys({})", x.s), if n.contains("keys") { (**k).clone() } else { (**v).clone() })),
                    (Ty::Map(_, v), "values" | "into_values") => It::new(Head::Each(format!("values({})", x.s), (**v).clone())),
                    (Ty::Map(_, v), "values_mut") => {
                        let k = t.new_name();
                        let mut it = It::new(Head::Each(format!("keys({})", x.s), Ty::Unknown));
                        it.item = Some(X::new(format!("{}[{k}]", x.at(ATOM)), (**v).clone()));
                        it.pat = Some(k);
                        it.lent = Some(x.s.clone());
                        it
                    }
                    (Ty::Str, "bytes" | "chars" | "lines" | "split_whitespace") => It::new(Head::List(format!("{n}({})", x.s), Ty::List(Box::new(match n.as_str() { "bytes" => Ty::Int("u8"), "chars" => Ty::Char, _ => Ty::Str })))),
                    (Ty::Str, "split") => match t.pattern_text(arg.unwrap()) {
                        Some(p) => It::new(Head::List(format!("split({}, {p})", x.s), Ty::List(Box::new(Ty::Str)))),
                        None => It::new(Head::List("?".into(), Ty::List(Box::new(Ty::Str)))),
                    },
                    // a method of the program with such a name
                    (Ty::Shape(_), _) => {
                        let x = t.called(m, x, None);
                        t.scope.push(HashMap::new());
                        return over(t, x, &m.receiver);
                    }
                    (Ty::Unknown, _) if !t.last => It::new(Head::List("?".into(), Ty::List(Box::new(Ty::Unknown)))),
                    (Ty::No(f), _) => {
                        let f = f.clone();
                        t.gap(&f, s);
                        It::new(Head::List("?".into(), Ty::List(Box::new(Ty::Unknown))))
                    }
                    _ => {
                        t.own(format!("the iterator {n}"), s);
                        It::new(Head::List("?".into(), Ty::List(Box::new(Ty::Unknown))))
                    }
                };
                t.scope.push(HashMap::new());
                return r;
            }
            _ => {
                match n.as_str() {
                    "par_iter_mut" | "par_chunks" => t.gap("changing a list on all cores", s),
                    _ => t.own(format!("the iterator {n}"), s),
                };
                t.scope.push(HashMap::new());
                return It::new(Head::List("?".into(), Ty::List(Box::new(Ty::Unknown))));
            }
        }
    }
    let mut it = source(t, &m.receiver);
    match n.as_str() {
        "copied" | "cloned" | "by_ref" | "into_iter" | "iter" | "with_min_len" | "fuse" | "into_par_iter" => {
            it.par |= n == "into_par_iter";
        }
        "map" => {
            let x = t.round(&mut it, arg.unwrap(), None);
            it.item = Some(x);
        }
        "filter" => {
            // the item is lent to the closure and goes on afterwards
            let x = t.item(&mut it);
            let c = t.apply(&mut it.pre, arg.unwrap(), vec![x.clone()], Some(&Ty::Bool));
            it.pre.push(format!("if !({}) {{ continue; }}", c.s));
            it.item = Some(x);
        }
        "take_while" => {
            let x = t.item(&mut it);
            let c = t.apply(&mut it.pre, arg.unwrap(), vec![x.clone()], Some(&Ty::Bool));
            it.pre.push(format!("if !({}) {{ break; }}", c.s));
            it.item = Some(x);
            if !it.outer.is_empty() {
                t.own("take_while in nested loops", s);
            }
        }
        "filter_map" | "flatten" | "flat_map" | "map_while" => {
            let x = match n.as_str() {
                "flatten" => t.item(&mut it),
                "flat_map" => {
                    // the closure gives another chain: a loop inside this one
                    if let Some((c, body)) = arg.and_then(|a| if let syn::Expr::Closure(c) = a { inner(c) } else { None }) {
                        let v: Vec<&syn::Pat> = c.inputs.iter().collect();
                        t.bind_item(&mut it, v[0]);
                        let (stmts, tail) = body;
                        if !stmts.is_empty() {
                            let (v, _) = t.stmts(stmts, None);
                            it.pre.extend(v);
                        }
                        let mut b = source(t, tail);
                        // the scope of the inner loop goes together with that of the outer one
                        let names = t.scope.pop().unwrap();
                        t.scope.last_mut().unwrap().extend(names);
                        let open = it.open();
                        let mut o = it.outer;
                        o.push(open);
                        o.append(&mut b.outer);
                        b.outer = o;
                        b.par = false;
                        return b;
                    }
                    t.round(&mut it, arg.unwrap(), None)
                }
                _ => t.round(&mut it, arg.unwrap(), None),
            };
            match x.t.clone() {
                Ty::Opt(ty) => {
                    let k = t.new_name();
                    it.pre.push(format!("let Some({k}) = {} else {{ {}; }};", x.s, if n == "map_while" { "break" } else { "continue" }));
                    it.item = Some(X::new(k, *ty));
                }
                Ty::List(_) => {
                    let open = it.open();
                    let mut b = It::new(Head::List(x.s, x.t));
                    b.outer = it.outer;
                    b.outer.push(open);
                    return b;
                }
                _ => {
                    if t.last {
                        t.own(format!("{n} of a value whose type is not known"), s);
                    }
                    it.item = Some(X::new("?", Ty::Unknown));
                }
            }
        }
        "enumerate" => {
            if it.item.is_none() && it.pat.is_none() && it.outer.is_empty() && it.pre.is_empty() {
                match it.head {
                    Head::List(s, ty) => it.head = Head::Enumerate(s, ty),
                    _ => return t.kept(it, |l, ty| Head::Enumerate(l, ty)),
                }
            } else {
                return t.kept(it, |l, ty| Head::Enumerate(l, ty));
            }
        }
        "zip" if it.lent.is_some() && matches!(it.head, Head::List(..)) && it.item.is_none() && it.pat.is_none() && it.pre.is_empty() => {
            // the first one is changed
            t.scope.pop();
            let other = source(t, arg.unwrap());
            if other.lent.is_some() {
                t.own("two lists that change together", s);
            }
            let b = t.as_text(other);
            t.scope.push(HashMap::new());
            let Head::List(l, ty) = it.head else { unreachable!() };
            it.head = Head::Zip(l, ty, b.s, b.t);
        }
        "zip" => {
            let a = t.as_text(it);
            let other = source(t, arg.unwrap());
            let b = t.as_text(other);
            t.scope.push(HashMap::new());
            return It::new(Head::Zip(a.s, a.t, b.s, b.t));
        }
        "chain" => {
            let a = t.as_text(it);
            let other = source(t, arg.unwrap());
            let b = t.as_text(other);
            t.scope.push(HashMap::new());
            let k = t.new_name();
            let mut ty = a.t.clone();
            ty.learn(&b.t);
            if !ty.known() && t.last {
                t.own("chain of lists whose type is not known", s);
            }
            let say = t.say(&ty);
            return It::new(Head::List(format!("{{ var {k}: {say} = {}; append(&mut {k}, {}); {k} }}", a.s, b.s), ty));
        }
        "rev" | "skip" | "take" | "step_by" => {
            let k = arg.map(|a| t.e(a, None));
            let simple = it.item.is_none() && it.pat.is_none() && it.outer.is_empty() && it.pre.is_empty() && it.lent.is_none();
            if !simple || !matches!(it.head, Head::List(..) | Head::Range(..)) {
                if it.lent.is_some() {
                    t.own(format!("{n} of items that change"), s);
                }
                it = t.kept(it, Head::List);
            }
            let name = t.new_name();
            match (&it.head, n.as_str()) {
                (Head::List(l, ty), "skip") => it.head = Head::List(format!("{}[min({}, len({l}))..]", atom(l), k.unwrap().s), list_of(ty)),
                (Head::List(l, ty), "take") => it.head = Head::List(format!("{}[..min({}, len({l}))]", atom(l), k.unwrap().s), list_of(ty)),
                (Head::List(l, ty), _) => {
                    let (rounds, at) = match n.as_str() {
                        "rev" => (format!("len({l})"), format!("len({l}) - 1 - {name}")),
                        _ => {
                            let z = k.unwrap().at(8);
                            (format!("(len({l}) + {z} - 1) / {z}"), format!("{name} * {z}"))
                        }
                    };
                    let i = ty.item().cloned().unwrap_or(Ty::Unknown);
                    it.item = Some(X::new(format!("{}[{at}]", atom(l)), i));
                    it.head = Head::Range("0".into(), rounds, false, Ty::Int("usize"));
                    it.pat = Some(name);
                }
                (Head::Range(a, b, closed, ty), _) => {
                    let ty = ty.clone();
                    let one = if *closed { " + 1" } else { "" };
                    let (a, b) = (a.clone(), format!("{b}{one}"));
                    match n.as_str() {
                        "skip" => it.head = Head::Range(format!("{a} + {}", k.unwrap().at(6)), b, false, ty),
                        "take" => it.head = Head::Range(a.clone(), format!("min({b}, {a} + {})", k.unwrap().at(6)), false, ty),
                        "rev" => {
                            it.item = Some(X { s: if a == "0" { format!("{b} - 1 - {name}") } else { format!("{b} - 1 - ({name} - ({a}))") }, t: ty.clone(), p: 6 });
                            it.head = Head::Range(a, b, false, ty);
                            it.pat = Some(name);
                        }
                        _ => {
                            let z = k.unwrap().at(8);
                            it.item = Some(X { s: if a == "0" { format!("{name} * {z}") } else { format!("{a} + {name} * {z}") }, t: ty.clone(), p: 6 });
                            it.head = Head::Range("0".into(), format!("({b} - ({a}) + {z} - 1) / {z}"), false, ty);
                            it.pat = Some(name);
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        _ => _ = t.own(format!("the iterator {n}"), s),
    }
    it
}

fn list_of(t: &Ty) -> Ty {
    Ty::List(Box::new(t.item().cloned().unwrap_or(Ty::Unknown)))
}
fn atom(s: &str) -> String {
    if s.ends_with('}') || s.starts_with('-') || s.contains(' ') && !s.ends_with([')', ']']) { format!("({s})") } else { s.into() }
}

/// The statements and the last expression of a closure, if that is another chain
type Inside<'a> = (&'a [syn::Stmt], &'a syn::Expr);
fn inner(c: &syn::ExprClosure) -> Option<(&syn::ExprClosure, Inside<'_>)> {
    match &*c.body {
        syn::Expr::Block(b) => {
            let (syn::Stmt::Expr(e, None), rest) = b.block.stmts.split_last()? else { return None };
            is_iter(e).then_some((c, (rest, e)))
        }
        e => is_iter(e).then_some((c, (&[][..], e))),
    }
}

struct Leaves(bool);
impl Leaves {
    fn of(e: &syn::Expr) -> bool {
        let mut l = Leaves(false);
        syn::visit::Visit::visit_expr(&mut l, e);
        l.0
    }
}
impl<'a> syn::visit::Visit<'a> for Leaves {
    fn visit_expr_return(&mut self, _: &'a syn::ExprReturn) {
        self.0 = true;
    }
    fn visit_expr_try(&mut self, _: &'a syn::ExprTry) {
        self.0 = true;
    }
    fn visit_expr_closure(&mut self, _: &'a syn::ExprClosure) {}
}

/// `|a, b| key(a).total_cmp(&key(b))`: the key, and whether the order is turned round
fn order(f: &syn::Expr) -> Option<(syn::Pat, syn::Expr, bool)> {
    use quote::ToTokens;
    if let syn::Expr::Path(p) = f {
        let last = p.path.segments.last()?.ident.to_string();
        return ["total_cmp", "cmp", "partial_cmp"].contains(&last.as_str()).then(|| (syn::parse_quote!(k_), syn::parse_quote!(k_), false));
    }
    let syn::Expr::Closure(c) = f else { return None };
    let mut e = &*c.body;
    if let syn::Expr::Block(b) = e {
        if let [syn::Stmt::Expr(x, None)] = &b.block.stmts[..] {
            e = x;
        }
    }
    while let syn::Expr::MethodCall(m) = e {
        if ["unwrap", "expect", "unwrap_or"].contains(&m.method.to_string().as_str()) { e = &m.receiver } else { break }
    }
    let syn::Expr::MethodCall(m) = e else { return None };
    if !["total_cmp", "partial_cmp", "cmp"].contains(&m.method.to_string().as_str()) {
        return None;
    }
    let mut b = m.args.first()?;
    while let syn::Expr::Reference(r) = b {
        b = &r.expr;
    }
    let a = &*m.receiver;
    let v: Vec<&syn::Pat> = c.inputs.iter().collect();
    let [p, q] = v[..] else { return None };
    let names = |p: &syn::Pat| p.to_token_stream().into_iter().flat_map(flat).filter_map(|t| if let proc_macro2::TokenTree::Ident(i) = t { Some(i.to_string()) } else { None }).collect::<Vec<_>>();
    let (na, nb) = (names(p), names(q));
    let text = |e: &syn::Expr, from: &[String], to: &[String]| {
        let mut last = String::new();
        let s = e.to_token_stream().into_iter().flat_map(flat).map(|t| {
            let s = t.to_string();
            let r = from.iter().position(|n| *n == s && last != ".").and_then(|k| to.get(k).cloned()).unwrap_or(s);
            last = r.clone();
            r
        }).filter(|s| s != "*" && s != "&").collect::<Vec<_>>().join(" ");
        // (*a).x and a.x are the same
        s.replace("( ", "").replace(" )", "")
    };
    if text(a, &na, &nb) == text(b, &[], &[]) {
        return Some((p.clone(), a.clone(), false));
    }
    if text(a, &nb, &na) == text(b, &[], &[]) {
        return Some((q.clone(), a.clone(), true));
    }
    None
}
fn flat(t: proc_macro2::TokenTree) -> Vec<proc_macro2::TokenTree> {
    use proc_macro2::{Delimiter, Punct, Spacing, TokenTree as T};
    match t {
        T::Group(g) => {
            let (a, b) = match g.delimiter() { Delimiter::Parenthesis => ('(', ')'), Delimiter::Bracket => ('[', ']'), _ => ('{', '}') };
            // only their looks matter here
            let p = |c: char| T::Literal(proc_macro2::Literal::character(c));
            let _ = Punct::new('.', Spacing::Alone);
            std::iter::once(p(a)).chain(g.stream().into_iter().flat_map(flat)).chain([p(b)]).collect()
        }
        t => vec![t],
    }
}

impl Tx<'_> {
    /// Gives the item of a round these names
    pub fn bind_item(&mut self, it: &mut It, p: &syn::Pat) {
        let p = if let syn::Pat::Type(t) = strip(p) { &*t.pat } else { p };
        let ty = it.item_ty();
        if let Some(x) = it.item.take() {
            if let (Some(_), syn::Pat::Ident(n), Head::Each(..)) = (&it.lent, strip(p), &it.head) {
                // the values of a map, by their keys
                self.put(&n.ident.to_string(), Local { kin: x.s, ty: x.t, key: key(n.ident.span()) });
                it.lent = None;
                return;
            }
            if it.lent.is_some() {
                self.own("items that change and are given other names", p.span());
            }
            let v = self.bind(p, x);
            it.pre.extend(v);
            return;
        }
        let p = strip(p);
        // items changed in place
        if let Some(l) = it.lent.clone() {
            if let (Head::List(s, _), true) = (&it.head, crate::translate::cut(&l).is_some()) {
                // a part of a list: by number
                let k = self.new_name();
                match p {
                    syn::Pat::Ident(n) => self.put(&n.ident.to_string(), Local { kin: crate::translate::at_place(&l, &k), ty, key: key(n.ident.span()) }),
                    syn::Pat::Wild(_) => {}
                    _ => _ = self.own("this pattern of items that change", p.span()),
                }
                it.head = Head::Range("0".into(), format!("len({s})"), false, Ty::Int("usize"));
                it.lent = None;
                it.pat = Some(k);
                return;
            }
            match (&it.head, p) {
                (Head::List(..), syn::Pat::Ident(n)) => {
                    // a loop over places: works for items of every kind
                    let k = self.name(&n.ident, ty);
                    it.pat = Some(k);
                    return;
                }
                (Head::List(..), syn::Pat::Tuple(v)) => {
                    let k = self.new_name();
                    if let Ty::Tuple(t) = &ty {
                        for (i, (p, t)) in v.elems.iter().zip(t).enumerate() {
                            match strip(p) {
                                syn::Pat::Ident(n) => self.put(&n.ident.to_string(), Local { kin: format!("{k}.{i}"), ty: t.clone(), key: key(n.ident.span()) }),
                                syn::Pat::Wild(_) => {}
                                _ => _ = self.own("this pattern of items that change", p.span()),
                            }
                        }
                    }
                    it.pat = Some(k);
                    return;
                }
                (Head::Enumerate(..), syn::Pat::Tuple(v)) | (Head::Zip(..), syn::Pat::Tuple(v)) if v.elems.len() == 2 => {
                    // by number
                    let Ty::Tuple(t) = &ty else { unreachable!() };
                    let (first, second) = (strip(&v.elems[0]), strip(&v.elems[1]));
                    let list = match &it.head { Head::Enumerate(l, _) => l.clone(), Head::Zip(a, ..) => a.clone(), _ => l };
                    let zip = if let Head::Zip(_, _, b, tb) = &it.head { Some((b.clone(), tb.clone())) } else { None };
                    let (item, item_t) = if zip.is_some() { (first, &t[0]) } else { (second, &t[1]) };
                    let k = match (zip.is_some(), first) {
                        (false, syn::Pat::Ident(n)) => self.name(&n.ident, Ty::Int("usize")),
                        _ => self.new_name(),
                    };
                    match item {
                        syn::Pat::Ident(n) => self.put(&n.ident.to_string(), Local { kin: crate::translate::at_place(&atom(&list), &k), ty: item_t.clone(), key: key(n.ident.span()) }),
                        syn::Pat::Wild(_) => {}
                        p => _ = self.own("this pattern of items that change", p.span()),
                    }
                    let mut end = format!("len({list})");
                    if let Some((b, _)) = zip {
                        // the other list stays as it was
                        let v = self.bind(second, X::new(format!("{}[{k}]", atom(&b)), t[1].clone()));
                        it.pre.extend(v);
                        end = format!("min({end}, len({b}))");
                    }
                    it.head = Head::Range("0".into(), end, false, Ty::Int("usize"));
                    it.lent = None;
                    it.pat = Some(k);
                    return;
                }
                (Head::Pairs(m, ..), syn::Pat::Tuple(v)) if v.elems.len() == 2 => {
                    let Ty::Tuple(t) = &ty else { unreachable!() };
                    let k = match strip(&v.elems[0]) {
                        syn::Pat::Ident(n) => self.name(&n.ident, t[0].clone()),
                        syn::Pat::Wild(_) => self.new_name(),
                        q => {
                            let k = self.new_name();
                            let v = self.bind(q, X::new(k.clone(), t[0].clone()));
                            it.pre.extend(v);
                            k
                        }
                    };
                    match strip(&v.elems[1]) {
                        syn::Pat::Ident(n) => self.put(&n.ident.to_string(), Local { kin: format!("{}[{k}]", atom(m)), ty: t[1].clone(), key: key(n.ident.span()) }),
                        syn::Pat::Wild(_) => {}
                        p => _ = self.own("this pattern of items that change", p.span()),
                    }
                    it.head = Head::Each(format!("keys({m})"), t[0].clone());
                    it.lent = None;
                    it.pat = Some(k);
                    return;
                }
                _ => {
                    self.own("this loop over items that change", p.span());
                    return;
                }
            }
        }
        // a counter that is used as a small integer
        if let (Head::Range(.., Ty::Int("open")), syn::Pat::Ident(n)) = (&it.head, p) {
            if let Some(Ty::Int(b)) = self.known.get(&key(n.ident.span())).cloned() {
                let t = Ty::Int(b);
                if let Some((w, _)) = t.narrow() {
                    let k = self.new_name();
                    let v = self.bind(p, X::new(format!("{w}({k})"), t));
                    it.pre.extend(v);
                    it.pat = Some(k);
                    return;
                }
            }
        }
        match (&it.head, p) {
            (Head::Enumerate(..) | Head::Zip(..) | Head::Pairs(..), syn::Pat::Tuple(v)) if v.elems.len() == 2 => {
                let Ty::Tuple(t) = &ty else { unreachable!() };
                let mut names = Vec::new();
                for (p, t) in v.elems.iter().zip(t) {
                    match strip(p) {
                        syn::Pat::Wild(_) => names.push("_".into()),
                        syn::Pat::Ident(n) if n.mutability.is_none() && n.subpat.is_none() => names.push(self.name(&n.ident, t.clone())),
                        q => {
                            let k = self.new_name();
                            names.push(k.clone());
                            let b = self.bind(q, X::new(k, t.clone()));
                            it.pre.extend(b);
                        }
                    }
                }
                it.pat = Some(format!("({})", names.join(", ")));
            }
            (Head::List(..) | Head::Range(..) | Head::Each(..), syn::Pat::Ident(n)) if n.mutability.is_none() && n.subpat.is_none() => {
                it.pat = Some(self.name(&n.ident, ty));
            }
            (Head::List(..) | Head::Range(..) | Head::Each(..), syn::Pat::Wild(_)) => it.pat = Some("_".into()),
            (_, p) => {
                let x = self.item(it);
                let v = self.bind(p, x);
                it.pre.extend(v);
                it.item = None;
            }
        }
    }

    /// The item of a round as an expression
    pub fn item(&mut self, it: &mut It) -> X {
        if let Some(x) = &it.item {
            // a longer expression that is used more than once gets a name
            if x.s.chars().all(|c| c.is_alphanumeric() || "_.\u{1}\u{2}[]".contains(c)) {
                return x.clone();
            }
            let k = self.new_name();
            let x = self.tell(x.clone());
            let s = listed(self, x.clone());
            it.pre.push(format!("let {k} = {s};"));
            let x = X::new(k, x.t.clone());
            it.item = Some(x.clone());
            return x;
        }
        let t = it.item_ty();
        let x = match &it.head {
            Head::List(..) | Head::Range(..) | Head::Each(..) => {
                let k = self.new_name();
                it.pat = Some(k.clone());
                X::new(k, t)
            }
            _ => {
                let (a, b) = (self.new_name(), self.new_name());
                it.pat = Some(format!("({a}, {b})"));
                X::new(format!("({a}, {b})"), t)
            }
        };
        it.item = Some(x.clone());
        x
    }

    /// What the closure makes of the item of a round
    fn round(&mut self, it: &mut It, f: &syn::Expr, want: Option<&Ty>) -> X {
        if let syn::Expr::Closure(c) = f {
            if c.inputs.len() == 1 {
                self.bind_item(it, &c.inputs[0]);
                return self.inside(&mut it.pre, &c.body, want);
            }
        }
        let x = self.item(it);
        self.apply(&mut it.pre, f, vec![x], want)
    }
    /// The body of a closure whose parameters have their names already
    fn inside(&mut self, pre: &mut Vec<String>, body: &syn::Expr, want: Option<&Ty>) -> X {
        if Leaves::of(body) {
            // called, so that `return` leaves only it
            let c: syn::ExprClosure = syn::ExprClosure { attrs: Vec::new(), lifetimes: None, constness: None, movability: None, asyncness: None, capture: None, or1_token: syn::Token![|](body.span()), inputs: Default::default(), or2_token: syn::Token![|](body.span()), output: syn::ReturnType::Default, body: Box::new(body.clone()) };
            return self.apply(pre, &syn::Expr::Closure(c), Vec::new(), want);
        }
        let old = self.pre.replace(Vec::new());
        let x = match body {
            syn::Expr::Block(b) if b.label.is_none() => {
                // its names may hide others, but the lines run in order
                self.scope.push(HashMap::new());
                let (v, x) = self.stmts(&b.block.stmts, want);
                let names = self.scope.pop().unwrap();
                self.scope.last_mut().unwrap().extend(names);
                pre.extend(self.pre.replace(Vec::new()).unwrap());
                pre.extend(v);
                x
            }
            e => {
                let x = self.e(e, want);
                if let Some(w) = want {
                    self.learn(e, w);
                }
                x
            }
        };
        pre.extend(std::mem::replace(&mut self.pre, old).unwrap());
        x
    }
    /// Writes a closure at the place where it is called
    pub fn apply(&mut self, pre: &mut Vec<String>, f: &syn::Expr, args: Vec<X>, want: Option<&Ty>) -> X {
        match f {
            syn::Expr::Reference(r) => self.apply(pre, &r.expr, args, want),
            // one that can leave early is called instead
            syn::Expr::Closure(c) if c.inputs.len() == args.len() && Leaves::of(&c.body) => {
                for (p, x) in c.inputs.iter().zip(&args).filter(|x| x.1.t.known()) {
                    let p = if let syn::Pat::Type(t) = p { &*t.pat } else { p };
                    self.known.insert(key(p.span()), x.t.clone());
                }
                let n = syn::Ident::new(&self.new_name(), c.or1_token.span);
                let at = key(n.span());
                if let Some(w) = want.filter(|w| **w != Ty::Unknown) {
                    self.known.insert((at.0, at.1 + 100_000), w.clone());
                }
                self.closure(&n, c, pre);
                let l = self.find(&n.to_string()).unwrap();
                let (k, Ty::Fn(_, r)) = (l.kin.clone(), l.ty.clone()) else { unreachable!() };
                if r.known() {
                    self.known.insert((at.0, at.1 + 100_000), (*r).clone());
                }
                let v: Vec<String> = args.into_iter().map(|x| listed(self, x)).collect();
                X::new(format!("{k}({})", v.join(", ")), *r)
            }
            syn::Expr::Closure(c) if c.inputs.len() == args.len() => {
                for (p, x) in c.inputs.iter().zip(args) {
                    let q = if let syn::Pat::Type(t) = p { &*t.pat } else { p };
                    let simple = x.s.chars().all(|c| c.is_alphanumeric() || c == '_');
                    match strip(q) {
                        syn::Pat::Ident(n) if simple && n.mutability.is_none() && n.subpat.is_none() => self.put(&n.ident.to_string(), Local { kin: x.s, ty: x.t, key: key(n.ident.span()) }),
                        syn::Pat::Wild(_) => {}
                        _ => {
                            let v = self.bind(q, x);
                            pre.extend(v);
                        }
                    }
                }
                self.inside(pre, &c.body, want)
            }
            syn::Expr::Path(p) => self.apply_path(p, args),
            _ => self.own("a closure that is made elsewhere", f.span()),
        }
    }

    /// The items as a list. Takes the scope away
    pub fn as_text(&mut self, mut it: It) -> X {
        if it.item.is_none() && it.pat.is_none() && it.outer.is_empty() && it.pre.is_empty() {
            if let Head::List(s, t) = &it.head {
                self.scope.pop();
                if let Ty::Arr(..) = t {
                    return X::new(format!("{}[..]", atom(s)), list_of(t));
                }
                return X::new(s.clone(), t.clone());
            }
        }
        let x = match it.item.take() {
            Some(x) => self.tell(x),
            None => self.item(&mut it),
        };
        let x = if x.t == Ty::Never { X::new("?", Ty::Unknown) } else { x };
        let t = Ty::List(Box::new(x.t.clone()));
        let last = listed(self, x);
        self.scope.pop();
        if it.outer.is_empty() {
            return X::new(format!("[{}\n{last}\n}}]", it.open()), t);
        }
        if !t.known() && self.last {
            self.own("nested loops whose type is not known", proc_macro2::Span::call_site());
        }
        let (k, say) = (self.new_name(), self.say(&t));
        let close = "\n}".repeat(it.outer.len() + 1);
        X::new(format!("{{\nvar {k}: {say} = [];\n{}\n{}\npush(&mut {k}, {last});{close}\n{k}\n}}", it.outer.join("\n"), it.open()), t)
    }
    /// Makes the list first and starts again from it
    fn kept(&mut self, it: It, head: impl Fn(String, Ty) -> Head) -> It {
        let x = self.as_text(it);
        self.scope.push(HashMap::new());
        It::new(head(x.s, x.t))
    }
    /// A loop that changes something outside it, and gives that. Takes the scope away
    fn run(&mut self, before: &str, it: &It, body: &str, last: &str) -> String {
        self.scope.pop();
        let close = "\n}".repeat(it.outer.len() + 1);
        let outer = it.outer.iter().map(|s| format!("{s}\n")).collect::<String>();
        let mut it2 = it.open();
        if it.par {
            it2 = it2.replacen("for par ", "for ", 1);
        }
        format!("{{\n{before}\n{outer}{it2}\n{body}{close}\n{last}\n}}")
    }

    /// The call at the end of a chain
    pub fn consume(&mut self, m: &syn::ExprMethodCall, want: Option<&Ty>) -> X {
        let n = m.method.to_string();
        let s = m.span();
        let arg = |k: usize| &m.args[k];
        // the type in `::<..>`
        let turbo = m.turbofish.as_ref().and_then(|t| t.args.first()).and_then(|a| if let syn::GenericArgument::Type(t) = a { Some(self.ts.ty(&self.at, self.me.as_ref(), t)) } else { None });
        let mut it = self.source(&m.receiver);
        if it.lent.is_some() && n != "for_each" {
            self.own("a chain over items that change", s);
        }
        let first = |name: &str, it: &It, last: &str| if name == "list" { format!("[{}\n{last}\n}}]", it.open()) } else { format!("{name}({}\n{last}\n}})", it.open()) };
        match n.as_str() {
            "collect" | "to_vec" => {
                let w = turbo.or_else(|| want.cloned());
                match &w {
                    Some(Ty::No(f)) => {
                        let f = f.clone();
                        self.scope.pop();
                        return self.gap(&f, s);
                    }
                    Some(Ty::Str) => {
                        let x = self.as_text(it);
                        if !matches!(x.t.item(), Some(Ty::Str | Ty::Char)) && self.last {
                            return self.own("a string gathered from values whose type is not known", s);
                        }
                        return X::new(format!("join({}, \"\")", x.s), Ty::Str);
                    }
                    Some(w @ (Ty::Map(..) | Ty::Set(_))) => return self.gathered(it, w.clone()),
                    Some(Ty::Opt(_) | Ty::Res(..)) => return self.whole_or_none(it, w.clone().unwrap(), s),
                    _ => {}
                }
                if let (Some(Ty::List(t)), Some(x)) = (&w, &mut it.item) {
                    x.t.learn(t);
                }
                let mut x = self.as_text(it);
                if let Some(w) = &w {
                    x.t.learn(w);
                }
                x
            }
            "sum" | "product" => {
                let mut x = match it.item.take() {
                    Some(x) => x,
                    None => self.item(&mut it),
                };
                if let Some(t) = turbo.or_else(|| want.cloned()).filter(|t| t.float() || t.int()) {
                    x.t = t;
                }
                let t = x.t.clone();
                if n == "sum" && it.outer.is_empty() && t.int() {
                    it.par = false;
                    self.scope.pop();
                    return X::new(first("sum", &it, &x.s), t);
                }
                let (k, op, start) = match (n.as_str(), &t) {
                    // the sum of nothing is -0.0 in Rust
                    ("sum", Ty::F32) => (self.new_name(), "+", "-0.0"),
                    ("sum", Ty::F64) => (self.new_name(), "+", "f64(-0.0)"),
                    ("sum", _) => (self.new_name(), "+", "0"),
                    (_, Ty::F32) => (self.new_name(), "*", "1.0"),
                    (_, Ty::F64) => (self.new_name(), "*", "f64(1.0)"),
                    _ => (self.new_name(), "*", "1"),
                };
                if !t.float() && !t.int() && self.last {
                    self.own("a sum whose type is not known", s);
                }
                let say = if t.narrow().is_some() { format!(": {}", self.say(&t)) } else { String::new() };
                let r = self.run(&format!("var {k}{say} = {start};"), &it, &format!("{k} {op}= {};", x.s), &k);
                X::new(r, t)
            }
            "count" => {
                self.item(&mut it);
                it.par = false;
                if it.outer.is_empty() {
                    self.scope.pop();
                    return X::new(first("count", &it, "true"), Ty::Int("usize"));
                }
                let k = self.new_name();
                X::new(self.run(&format!("var {k} = 0;"), &it, &format!("{k} += 1;"), &k), Ty::Int("usize"))
            }
            "any" | "all" => {
                let c = self.round(&mut it, arg(0), Some(&Ty::Bool));
                it.par = false;
                if it.outer.is_empty() {
                    self.scope.pop();
                    return X::new(first(&n, &it, &c.s), Ty::Bool);
                }
                let k = self.new_name();
                let (start, body) = if n == "any" { ("false", format!("if {} {{ {k} = true; }}", c.s)) } else { ("true", format!("if !({}) {{ {k} = false; }}", c.s)) };
                X::new(self.run(&format!("var {k} = {start};"), &it, &body, &k), Ty::Bool)
            }
            "next" | "find" | "find_map" | "position" | "nth" => {
                it.par = false;
                if !it.outer.is_empty() {
                    self.scope.pop();
                    return self.own(format!("{n} in nested loops"), s);
                }
                let x = match n.as_str() {
                    "next" => self.item(&mut it),
                    "find" => {
                        let x = self.item(&mut it);
                        let c = self.apply(&mut it.pre, arg(0), vec![x.clone()], Some(&Ty::Bool));
                        it.pre.push(format!("if !({}) {{ continue; }}", c.s));
                        x
                    }
                    "find_map" => {
                        let x = self.round(&mut it, arg(0), None);
                        let Ty::Opt(t) = x.t.clone() else {
                            self.scope.pop();
                            return self.own("find_map of a value whose type is not known", s);
                        };
                        let k = self.new_name();
                        it.pre.push(format!("let Some({k}) = {} else {{ continue; }};", x.s));
                        X::new(k, *t)
                    }
                    _ => {
                        it = self.kept(it, Head::Enumerate);
                        let (i, x) = (self.new_name(), self.new_name());
                        let t = if let Ty::Tuple(t) = it.item_ty() { t[1].clone() } else { Ty::Unknown };
                        it.pat = Some(format!("({i}, {x})"));
                        let x = X::new(x, t);
                        if n == "nth" {
                            let k = self.e(arg(0), None);
                            it.pre.push(format!("if {i} != {} {{ continue; }}", k.at(6)));
                            x
                        } else {
                            let c = self.apply(&mut it.pre, arg(0), vec![x], Some(&Ty::Bool));
                            it.pre.push(format!("if !({}) {{ continue; }}", c.s));
                            X::new(i, Ty::Int("usize"))
                        }
                    }
                };
                let t = Ty::Opt(Box::new(x.t.clone()));
                let l = listed(self, x);
                self.scope.pop();
                X::new(first("first", &it, &l), t)
            }
            "last" => {
                let x = self.item(&mut it);
                let t = Ty::Opt(Box::new(x.t.clone()));
                if !t.known() && self.last {
                    self.own("last of a value whose type is not known", s);
                }
                let (k, say) = (self.new_name(), self.say(&t));
                X::new(self.run(&format!("var {k}: {say} = None;"), &it, &format!("{k} = Some({});", x.s), &k), t)
            }
            "fold" => {
                let a = self.e(arg(0), want);
                let k = self.new_name();
                let x = self.item(&mut it);
                let mut t = a.t.clone();
                if let Some(w) = want {
                    if !t.known() || crate::translate::open_number(arg(0)) {
                        t = w.clone();
                    }
                }
                let start = if t != a.t { self.e(arg(0), Some(&t)).s } else { a.s };
                let mut body = Vec::new();
                // the running value may be changed in place: |mut a, x| { a += x; a }
                if let syn::Expr::Closure(c) = arg(1) {
                    if let syn::Pat::Ident(p) = strip(&c.inputs[0]) {
                        self.put(&p.ident.to_string(), Local { kin: k.clone(), ty: t.clone(), key: key(p.ident.span()) });
                        let v = self.bind(&c.inputs[1], x);
                        body.extend(v);
                        let r = self.inside(&mut body, &c.body, Some(&t.clone()));
                        if r.s != k {
                            body.push(format!("{k} = {};", r.s));
                        }
                        t.learn(&r.t);
                        let say = self.note(&t, &start);
                        let r = self.run(&format!("var {k}{say} = {start};"), &it, &body.join("\n"), &k);
                        return X::new(r, t);
                    }
                }
                let r = self.apply(&mut body, arg(1), vec![X::new(k.clone(), t.clone()), x], Some(&t.clone()));
                body.push(format!("{k} = {};", r.s));
                let say = self.note(&t, &start);
                X::new(self.run(&format!("var {k}{say} = {start};"), &it, &body.join("\n"), &k), t)
            }
            "max" | "min" | "max_by" | "min_by" | "max_by_key" | "min_by_key" => {
                let x = self.item(&mut it);
                let mut turned = false;
                let g = if n.ends_with("_by") {
                    let Some((p, e, r)) = order(arg(0)) else {
                        self.scope.pop();
                        return self.own("an order by more than one key", s);
                    };
                    turned = r;
                    let v = self.bind(&p, x.clone());
                    it.pre.extend(v);
                    self.inside(&mut it.pre, &e, None)
                } else if n.ends_with("_key") {
                    self.apply(&mut it.pre, arg(0), vec![x.clone()], None)
                } else {
                    x.clone()
                };
                let t = Ty::Opt(Box::new(x.t.clone()));
                if !(g.t.int() || g.t.float()) || !t.known() {
                    if self.last {
                        self.own("the largest by something that is not a number", s);
                    }
                    self.scope.pop();
                    return X::new("?", t);
                }
                let (b, g2, now, say) = (self.new_name(), self.new_name(), self.new_name(), self.say(&t));
                let z = self.zero(&g.t).unwrap();
                let gt = self.say(&g.t);
                // of equals, max gives the last and min the first
                let op = match (n.starts_with("max"), turned) {
                    (true, false) => ">=",
                    (true, true) => "<=",
                    (false, false) => "<",
                    (false, true) => ">",
                };
                it.pre.push(format!("let {now} = {};", g.s));
                X::new(self.run(&format!("var {b}: {say} = None;\nvar {g2}: {gt} = {z};"), &it, &format!("if is_none({b}) || {now} {op} {g2} {{\n{b} = Some({});\n{g2} = {now};\n}}", x.s), &b), t)
            }
            "for_each" => {
                let x = self.round(&mut it, arg(0), None);
                it.par = false;
                self.scope.pop();
                if !it.outer.is_empty() {
                    return self.own("for_each over nested loops", s);
                }
                X::new(format!("{}\n{}\n}}", it.open(), if x.s.is_empty() || x.s.ends_with(';') || x.s.ends_with('}') { x.s } else { format!("{};", x.s) }), Ty::Unit)
            }
            "unzip" => {
                let x = self.item(&mut it);
                let w = turbo.or_else(|| want.cloned());
                let mut t = if let Ty::Tuple(v) = &x.t { v.clone() } else { vec![Ty::Unknown, Ty::Unknown] };
                if let Some(Ty::Tuple(w)) = &w {
                    for (t, w) in t.iter_mut().zip(w) {
                        if let Ty::List(w) = w {
                            t.learn(w);
                        }
                    }
                }
                if t.iter().any(|t| !t.known()) && self.last {
                    self.own("unzip of values whose type is not known", s);
                }
                let (a, b, k) = (self.new_name(), self.new_name(), self.new_name());
                let (ta, tb) = (self.say(&t[0]), self.say(&t[1]));
                let r = self.run(&format!("var {a}: [{ta}] = [];\nvar {b}: [{tb}] = [];"), &it, &format!("let {k} = {};\npush(&mut {a}, {k}.0);\npush(&mut {b}, {k}.1);", x.s), &format!("({a}, {b})"));
                X::new(r, Ty::Tuple(t.into_iter().map(|t| Ty::List(Box::new(t))).collect()))
            }
            _ => {
                self.scope.pop();
                self.own(format!("{n} at the end of a chain"), s)
            }
        }
    }
    /// The items as a map or a set, whichever `t` is
    pub fn gathered(&mut self, it: It, mut t: Ty) -> X {
        let x = self.as_text(it);
        let i = match &x.t {
            Ty::Map(k, v) => Ty::Tuple(vec![(**k).clone(), (**v).clone()]),
            Ty::Set(k) => (**k).clone(),
            l => l.item().cloned().unwrap_or(Ty::Unknown),
        };
        match (&mut t, &i) {
            (Ty::Map(a, b), Ty::Tuple(v)) if v.len() == 2 => {
                a.learn(&v[0]);
                b.learn(&v[1]);
            }
            (Ty::Set(a), i) => _ = a.learn(i),
            _ => {}
        }
        let word = if matches!(t, Ty::Map(..)) { "map" } else { "set" };
        self.made(word, x, t)
    }
    /// `map([..])` or `set([..])` of a list
    pub fn made(&mut self, word: &str, x: X, t: Ty) -> X {
        // an item that needs to be told its type gets it from the map
        if t.known() && (t.told() || matches!(&t, Ty::Map(_, v) if matches!(**v, Ty::List(_) | Ty::Opt(_) | Ty::Map(..) | Ty::Set(_)))) {
            let (k, say) = (self.new_name(), self.say(&t));
            return X::new(format!("{{ let {k}: {say} = {word}({}); {k} }}", x.s), t);
        }
        X::new(format!("{word}({})", x.s), t)
    }
    /// `collect::<Result<Vec<_>, _>>()`, and the same into an option: the first that fails is the answer
    fn whole_or_none(&mut self, mut it: It, want: Ty, s: proc_macro2::Span) -> X {
        let x = match it.item.take() {
            Some(x) => x,
            None => self.item(&mut it),
        };
        let mut t = want;
        let (inside, res) = match (&mut t, &x.t) {
            (Ty::Opt(l), Ty::Opt(i)) => (l, i.clone()),
            (Ty::Res(l, e), Ty::Res(i, f)) => {
                e.learn(f);
                (l, i.clone())
            }
            _ => {
                self.scope.pop();
                return if self.last { self.own("collect into an option or a result", s) } else { X::new("?", t) };
            }
        };
        let kind = match &mut **inside {
            Ty::Set(k) => { k.learn(&res); "set" }
            Ty::Map(a, b) => {
                if let Ty::Tuple(v) = &*res {
                    if let [k, v] = &v[..] {
                        a.learn(k);
                        b.learn(v);
                    }
                }
                "map"
            }
            Ty::Unit => "",
            l => { l.learn(&Ty::List(res.clone())); "list" }
        };
        if !t.known() || !it.outer.is_empty() || kind.is_empty() {
            self.scope.pop();
            return if self.last || t.known() { self.own("collect into an option or a result", s) } else { X::new("?", t) };
        }
        let (all, bad, v, r) = (self.new_name(), self.new_name(), self.new_name(), self.new_name());
        let (list, say) = (self.say(&Ty::List(res)), self.say(&t));
        let all_of = if kind == "list" { all.clone() } else { format!("{kind}({all})") };
        let text = if let Ty::Res(_, e) = &t {
            let e = self.say(e);
            self.run(&format!("var {all}: {list} = [];\nvar {bad}: {e}? = None;"), &it, &format!("match {} {{\nOk({v}) => {{ push(&mut {all}, {v}); }}\nErr({v}) => {{ {bad} = Some({v}); break; }}\n}}", x.s), &format!("let {r}: {say} = match {bad} {{ Some({v}) => Err({v}), None => Ok({all_of}) }};\n{r}"))
        } else {
            self.run(&format!("var {all}: {list} = [];\nvar {bad} = false;"), &it, &format!("if let Some({v}) = {} {{ push(&mut {all}, {v}); }} else {{ {bad} = true; break; }}", x.s), &format!("if {bad} {{ None }} else {{ Some({all_of}) }}"))
        };
        X::new(text, t)
    }
    /// The type after a name, where the text alone could be read differently
    fn note(&mut self, t: &Ty, start: &str) -> String {
        if t.known() && (matches!(t, Ty::List(_)) || t.told() || start.contains("None")) { format!(": {}", self.say(t)) } else { String::new() }
    }
    /// The key of `sort_by`, `max_by`: see `order`
    pub fn order_of(f: &syn::Expr) -> Option<(syn::Pat, syn::Expr, bool)> {
        order(f)
    }
}
