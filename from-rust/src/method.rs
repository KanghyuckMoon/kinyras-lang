//! Methods of Rust's own types.
use crate::translate::{ATOM, Tx, X, listed, strip};
use crate::types::Ty;
use proc_macro2::Span;
use std::collections::HashMap;
use syn::spanned::Spanned;

const SAME: &[&str] = &["clone", "to_owned", "as_ref", "as_deref", "as_slice", "copied", "cloned", "to_vec", "into_iter", "borrow", "as_mut_slice", "into_boxed_slice", "into_vec", "as_mut", "as_str", "to_string", "into"];

pub fn method(t: &mut Tx, m: &syn::ExprMethodCall, a: X, want: Option<&Ty>) -> X {
    let n = m.method.to_string();
    let s = m.span();
    if a.t == Ty::Json && matches!(n.as_str(), "as_str" | "to_string") {
        return t.json_method(m, a, &n);
    }
    if SAME.contains(&n.as_str()) && m.args.is_empty() {
        if n == "into" {
            return match want {
                Some(w) if (a.t.float() || a.t.int()) && (w.float() || w.int()) => t.convert(a, &w.clone(), s),
                Some(Ty::Str) if matches!(a.t, Ty::Str | Ty::Char) => X { t: Ty::Str, ..a },
                None if a.t == Ty::Str => a,
                Some(w) if *w == a.t || matches!((w, &a.t), (Ty::Vec(..), Ty::Vec(..))) => X { t: w.clone(), ..a },
                _ => t.own("into another type", s),
            };
        }
        if n == "to_string" {
            return match &a.t {
                Ty::Str | Ty::Char => X { t: Ty::Str, ..a },
                Ty::Int(_) | Ty::F32 | Ty::F64 | Ty::Bool => {
                    let a = t.tell(a);
                    X::new(format!("to_string({})", a.s), Ty::Str)
                }
                Ty::Unknown if !t.last => X::new("?", Ty::Str),
                Ty::Shape(_) => t.gap("traits", s),
                Ty::No(f) => t.gap(&f.clone(), s),
                _ => t.own("to_string of this", s),
            };
        }
        if n == "as_mut" || n == "as_mut_slice" {
            t.lang("places kept in a value (&mut)", s);
        }
        if let (Ty::Arr(i, _), "to_vec" | "into_vec" | "as_slice" | "into_boxed_slice") = (&a.t, n.as_str()) {
            return X::new(if a.s.starts_with('[') { a.s.clone() } else { format!("{}[..]", a.at(ATOM)) }, Ty::List(i.clone()));
        }
        return a;
    }
    let special = match a.t {
        Ty::F64 => t.time_method(m, &a, &n),
        Ty::Path => Some(t.path_method(m, &a, &n).unwrap_or_else(|| t.own(format!("{n} of a path"), s))),
        // of a name that a path gave
        Ty::Str if matches!(n.as_str(), "to_str" | "to_string_lossy" | "into_owned") => t.path_method(m, &a, &n),
        _ => None,
    };
    if let Some(x) = special {
        return x;
    }
    match a.t.clone() {
        Ty::F32 | Ty::F64 | Ty::Int(_) | Ty::Bool => {
            let w = a.t.clone();
            if w == Ty::Bool && n == "then" {
                let mut pre = Vec::new();
                t.scope.push(HashMap::new());
                let i = if let Some(Ty::Opt(i)) = want { Some((**i).clone()) } else { None };
                let x = t.apply(&mut pre, &m.args[0], Vec::new(), i.as_ref());
                t.scope.pop();
                let l = listed(t, x.clone());
                return X::new(format!("if {} {{\n{}\nSome({l})\n}} else {{ None }}", a.s, pre.join("\n")), Ty::Opt(Box::new(x.t)));
            }
            let v: Vec<X> = m.args.iter().map(|e| {
                let x = t.e(e, Some(if matches!(n.as_str(), "powi" | "pow" | "then_some") { &Ty::Int("i32") } else { &w }).filter(|_| w != Ty::Bool));
                if !matches!(n.as_str(), "powi" | "pow" | "then_some") {
                    t.learn(e, &w);
                }
                x
            }).collect();
            t.known_method(a, &n, v, want, s)
        }
        Ty::List(i) => list(t, m, a, *i, &n, want),
        Ty::Arr(i, k) => match n.as_str() {
            "len" => X::new(k.to_string(), Ty::Int("usize")),
            "is_empty" | "contains" | "first" | "last" | "get" | "swap" | "fill" | "iter_mut" | "get_mut" | "last_mut" | "first_mut" | "chunks_mut" | "chunks_exact_mut" | "split_at_mut" | "split_at" => list(t, m, a, *i, &n, want),
            "map" => {
                t.scope.push(HashMap::new());
                let x = t.new_name();
                let mut pre = Vec::new();
                let w = want.and_then(Ty::item).filter(|t| **t != Ty::Unknown).cloned();
                let r = t.apply(&mut pre, &m.args[0], vec![X::new(x.clone(), *i)], w.as_ref());
                if r.t == Ty::F32 && (k == 2 || k == 3) {
                    // a vector is written out
                    let mut v = Vec::new();
                    let parts = cut_items(&a.s).filter(|i| i.len() == k);
                    // a longer expression gets a name, so that it runs once
                    let mut first = Vec::new();
                    let from = if parts.is_some() { a.clone() } else { simple(t, &mut first, a.clone()) };
                    for c in 0..k {
                        let mut p = Vec::new();
                        let item = parts.as_ref().map_or_else(|| format!("{}[{c}]", from.at(ATOM)), |i| i[c].clone());
                        let r = t.apply(&mut p, &m.args[0], vec![X::new(item, m_item(&a.t))], w.as_ref());
                        v.push(if p.is_empty() { r.s } else { format!("{{\n{}\n{}\n}}", p.join("\n"), r.s) });
                    }
                    t.scope.pop();
                    return wrap(first, X::new(format!("[{}]", v.join(", ")), Ty::Vec(None, k)));
                }
                let r = t.tell(r);
                let l = listed(t, r.clone());
                t.scope.pop();
                X::new(format!("[for {x} in {} {{\n{}\n{l}\n}}]", a.s, pre.join("\n")), Ty::Arr(Box::new(r.t), k))
            }
            "sort" | "sort_by" | "sort_unstable" | "sort_unstable_by" | "sort_by_key" | "reverse" => t.gap("sorting or turning round an array", s),
            _ => t.own(format!("{n} of an array"), s),
        },
        Ty::Opt(i) => option(t, m, a, *i, &n, want),
        Ty::Vec(id, k) => match n.as_str() {
            "len" => X::new(k.to_string(), Ty::Int("usize")),
            "map" => {
                let mut pre = Vec::new();
                t.scope.push(HashMap::new());
                let mut v = Vec::new();
                let x = simple(t, &mut pre, a);
                for c in 0..k {
                    let mut p = Vec::new();
                    let r = t.apply(&mut p, &m.args[0], vec![X::new(format!("{}[{c}]", x.at(ATOM)), Ty::F32)], None);
                    v.push(if p.is_empty() { r } else { X::new(format!("{{\n{}\n{}\n}}", p.join("\n"), r.s), r.t) });
                }
                t.scope.pop();
                let ty = v[0].t.clone();
                let to = if matches!(ty, Ty::F32 | Ty::Unknown) { Ty::Vec(None, k) } else { Ty::Arr(Box::new(ty), k) };
                wrap(pre, X::new(format!("[{}]", v.iter().map(|x| x.s.clone()).collect::<Vec<_>>().join(", ")), to))
            }
            "to_array" => X { t: Ty::Vec(None, k), ..a },
            _ => {
                let _ = id;
                t.own(format!("{n} of a vector"), s)
            }
        },
        Ty::Str | Ty::Char => t.str_method(m, a, &n, want),
        Ty::Json => t.json_method(m, a, &n),
        Ty::Map(..) | Ty::Set(_) => t.map_method(m, a, &n),
        Ty::Res(..) => t.res_method(m, a, &n, want),
        Ty::Unknown => {
            m.args.iter().for_each(|e| {
                if !matches!(e, syn::Expr::Closure(_)) {
                    let x = t.e(e, None);
                    if n == "push" && x.t.known() {
                        t.learn(&m.receiver, &Ty::List(Box::new(x.t)));
                    }
                }
            });
            if t.last {
                return t.own(format!("{n} of a value whose type is not known"), s);
            }
            X::new("?", Ty::Unknown)
        }
        Ty::No(f) => t.gap(&f, s),
        _ => t.own(format!("the method {n}"), s),
    }
}

/// The type in `::<..>`
pub fn turbo(t: &Tx, a: &syn::PathArguments) -> Option<Ty> {
    let syn::PathArguments::AngleBracketed(a) = a else { return None };
    a.args.iter().find_map(|a| if let syn::GenericArgument::Type(x) = a { Some(t.ts.ty(&t.at, t.me.as_ref(), x)) } else { None })
}
fn m_item(t: &Ty) -> Ty {
    t.item().cloned().unwrap_or(Ty::Unknown)
}
/// The items of `[a, b, c]`
fn cut_items(s: &str) -> Option<Vec<String>> {
    let s = s.strip_prefix('[')?.strip_suffix(']')?;
    if s.starts_with("for ") {
        return None;
    }
    let (mut deep, mut from, mut v) = (0, 0, Vec::new());
    for (k, c) in s.char_indices() {
        match c {
            '(' | '[' | '{' => deep += 1,
            ')' | ']' | '}' => deep -= 1,
            ',' if deep == 0 => {
                v.push(s[from..k].trim().to_string());
                from = k + 1;
            }
            ';' if deep == 0 => {
                let n: usize = s[k + 1..].trim().parse().ok()?;
                return (n <= 3).then(|| vec![s[..k].trim().to_string(); n]);
            }
            _ => {}
        }
    }
    v.push(s[from..].trim().to_string());
    Some(v)
}
/// A short name for a value that is read more than once
fn simple(t: &mut Tx, pre: &mut Vec<String>, x: X) -> X {
    if x.s.chars().all(|c| c.is_alphanumeric() || "_.[]\u{1}\u{2}".contains(c)) {
        return x;
    }
    let k = t.new_name();
    let s = listed(t, x.clone());
    pre.push(format!("let {k} = {s};"));
    X::new(k, x.t)
}
fn wrap(pre: Vec<String>, x: X) -> X {
    if pre.is_empty() { x } else { X::new(format!("{{\n{}\n{}\n}}", pre.join("\n"), x.s), x.t) }
}

fn place(t: &mut Tx, e: &syn::Expr, ty: &Ty) -> String {
    t.arg(e, ty, true).trim_start_matches("&mut ").into()
}

fn list(t: &mut Tx, m: &syn::ExprMethodCall, a: X, i: Ty, n: &str, want: Option<&Ty>) -> X {
    let s = m.span();
    let l = Ty::List(Box::new(i.clone()));
    let arg = |k: usize| &m.args[k];
    let int = Ty::Int("usize");
    let l0 = a.at(ATOM);
    match n {
        "len" => X::new(format!("len({})", a.s), int),
        "is_empty" => X::new(format!("is_empty({})", a.s), Ty::Bool),
        "push" => {
            let p = place(t, &m.receiver, &l);
            let x = t.e(arg(0), (i != Ty::Unknown).then_some(&i));
            t.learn(&m.receiver, &Ty::List(Box::new(x.t.clone())));
            t.learn(arg(0), &i);
            X::new(format!("push(&mut {p}, {})", listed(t, x)), Ty::Unit)
        }
        "extend" | "extend_from_slice" | "append" => {
            let p = place(t, &m.receiver, &l);
            let x = if n == "append" {
                let syn::Expr::Reference(r) = arg(0) else { return t.own("append of a name", s) };
                let x = t.e(&r.expr, None);
                return X::new(format!("{{ append(&mut {p}, {}); {} = []; }}", x.s, x.s), Ty::Unit);
            } else if crate::iter::is_iter(arg(0)) {
                let it = t.source(arg(0));
                t.as_text(it)
            } else if let syn::Expr::Array(v) = arg(0) {
                t.as_list(v, (i != Ty::Unknown).then_some(&i))
            } else {
                t.e(arg(0), Some(&l))
            };
            t.learn(&m.receiver, &x.t.clone());
            if matches!(x.t, Ty::Opt(_)) {
                let k = t.new_name();
                return X::new(format!("if let Some({k}) = {} {{ push(&mut {p}, {k}); }}", x.s), Ty::Unit);
            }
            if let Ty::Vec(_, c) = x.t {
                return X::new(format!("append(&mut {p}, [for k in 0..{c} {{ {}[k] }}])", x.at(ATOM)), Ty::Unit);
            }
            X::new(format!("append(&mut {p}, {})", listed(t, x)), Ty::Unit)
        }
        "truncate" => {
            let p = place(t, &m.receiver, &l);
            let k = t.e(arg(0), None);
            X::new(format!("truncate(&mut {p}, min({}, len({p})))", k.s), Ty::Unit)
        }
        "clear" => X::new(format!("truncate(&mut {}, 0)", place(t, &m.receiver, &l)), Ty::Unit),
        "reserve" | "shrink_to_fit" => X::new("", Ty::Unit),
        "reverse" => X::new(format!("reverse(&mut {})", place(t, &m.receiver, &l)), Ty::Unit),
        "pop" => {
            let p = place(t, &m.receiver, &l);
            let k = t.new_name();
            X::new(format!("if is_empty({p}) {{ None }} else {{ let {k} = last({p}); truncate(&mut {p}, len({p}) - 1); Some({k}) }}"), Ty::Opt(Box::new(i)))
        }
        "fill" => {
            let p = place(t, &m.receiver, &l);
            let x = t.e(arg(0), Some(&i));
            let k = t.new_name();
            X::new(format!("for {k} in 0..len({p}) {{ {}[{k}] = {}; }}", p, x.s), Ty::Unit)
        }
        "swap" => {
            let p = place(t, &m.receiver, &l);
            let (x, y) = (t.e(arg(0), None).s, t.e(arg(1), None).s);
            let k = t.new_name();
            X::new(format!("{{ let {k} = {p}[{x}]; {p}[{x}] = {p}[{y}]; {p}[{y}] = {k}; }}"), Ty::Unit)
        }
        "resize" => {
            let p = place(t, &m.receiver, &l);
            let k = t.e(arg(0), None).s;
            let x = t.e(arg(1), (i != Ty::Unknown).then_some(&i));
            t.learn(&m.receiver, &Ty::List(Box::new(x.t.clone())));
            X::new(format!("{{ truncate(&mut {p}, min({k}, len({p}))); append(&mut {p}, [{}; max({k} - len({p}), 0)]); }}", x.s), Ty::Unit)
        }
        "first" | "last" => {
            let mut pre = Vec::new();
            let x = simple(t, &mut pre, a);
            let g = if n == "first" { format!("{}[0]", x.s) } else { format!("last({})", x.s) };
            let k = t.new_name();
            // `{ let k = ..; k }` makes an item that is itself short unambiguous
            let _ = k;
            wrap(pre, X::new(format!("if is_empty({}) {{ None }} else {{ Some({g}) }}", x.s), Ty::Opt(Box::new(i))))
        }
        "get" => {
            if matches!(arg(0), syn::Expr::Range(_)) {
                return t.own("get of a range", s);
            }
            let mut pre = Vec::new();
            let x = simple(t, &mut pre, a);
            let k = t.e(arg(0), None);
            let k = simple(t, &mut pre, k);
            wrap(pre, X::new(format!("if {} < len({}) {{ Some({}[{}]) }} else {{ None }}", k.at(6), x.s, x.s, k.s), Ty::Opt(Box::new(i))))
        }
        "contains" => {
            let x = t.e(arg(0), Some(&i));
            let k = t.new_name();
            X::new(format!("any(for {k} in {} {{ {k} == {} }})", a.s, x.at(6)), Ty::Bool)
        }
        "remove" | "swap_remove" => {
            let p = place(t, &m.receiver, &l);
            let x = t.e(arg(0), None).s;
            let (k, j) = (t.new_name(), t.new_name());
            if n == "swap_remove" {
                return X::new(format!("{{ let {k} = {p}[{x}]; {p}[{x}] = last({p}); truncate(&mut {p}, len({p}) - 1); {k} }}"), i);
            }
            let ty = t.say(&l);
            let r = t.new_name();
            X::new(format!("{{ let {j} = {x}; let {k} = {p}[{j}]; let {r}: {ty} = {p}[{j} + 1..]; truncate(&mut {p}, {j}); append(&mut {p}, {r}); {k} }}"), i)
        }
        "insert" => {
            let p = place(t, &m.receiver, &l);
            let j = t.e(arg(0), None).s;
            let x = t.e(arg(1), Some(&i)).s;
            let (k, r) = (t.new_name(), t.new_name());
            X::new(format!("{{ let {k} = {j}; let {r} = {p}[{k}..]; truncate(&mut {p}, {k}); push(&mut {p}, {x}); append(&mut {p}, {r}); }}"), Ty::Unit)
        }
        "retain" => {
            let p = place(t, &m.receiver, &l);
            let k = t.new_name();
            let mut pre = Vec::new();
            t.scope.push(HashMap::new());
            let c = t.apply(&mut pre, arg(0), vec![X::new(k.clone(), i)], Some(&Ty::Bool));
            t.scope.pop();
            pre.push(format!("if !({}) {{ continue; }}", c.s));
            X::new(format!("{p} = [for {k} in {p} {{\n{}\n{k}\n}}]", pre.join("\n")), Ty::Unit)
        }
        "dedup" => {
            let p = place(t, &m.receiver, &l);
            let k = t.new_name();
            X::new(format!("{p} = [for {k} in 0..len({p}) {{ if {k} > 0 && {p}[{k}] == {p}[{k} - 1] {{ continue; }} {p}[{k}] }}]"), Ty::Unit)
        }
        "sort" | "sort_unstable" | "sort_by" | "sort_unstable_by" | "sort_by_key" | "sort_unstable_by_key" | "sort_by_cached_key" => {
            let p = place(t, &m.receiver, &l);
            let k = t.new_name();
            let mut pre = Vec::new();
            let mut turned = false;
            t.scope.push(HashMap::new());
            let x = X::new(k.clone(), i.clone());
            let g = if n.contains("key") {
                t.apply(&mut pre, arg(0), vec![x], None)
            } else if n.contains("by") {
                match Tx::order_of(arg(0)) {
                    Some((q, e, r)) => {
                        turned = r;
                        let c: syn::ExprClosure = syn::parse_quote!(|k_| k_);
                        let mut c = c;
                        c.inputs = [q].into_iter().collect();
                        c.body = Box::new(e);
                        t.apply(&mut pre, &syn::Expr::Closure(c), vec![x], None)
                    }
                    None => {
                        t.scope.pop();
                        return t.gap("sorting by more than one key", s);
                    }
                }
            } else {
                x
            };
            t.scope.pop();
            let words = |t: &Ty| matches!(t, Ty::Str | Ty::Char | Ty::Bool) || t.int();
            if words(&g.t) && !g.t.int() || matches!(&g.t, Ty::Tuple(v) if v.iter().all(words)) {
                if turned {
                    return t.own("sorting backwards by text", s);
                }
                let body = if pre.is_empty() { g.s } else { format!("{{\n{}\n{}\n}}", pre.join("\n"), g.s) };
                return X::new(format!("sort_by(&mut {p}, |{k}| {body})"), Ty::Unit);
            }
            if !(g.t.int() || g.t.float()) {
                if t.last {
                    return t.gap("sorting by more than one key", s);
                }
                return X::new("?", Ty::Unit);
            }
            let g = if g.t.narrow().is_some() { X::new(format!("int({})", g.s), Ty::Int("i64")) } else { g };
            let g = if turned { format!("-{}", g.at(9)) } else { g.s };
            let body = if pre.is_empty() { g } else { format!("{{\n{}\n{g}\n}}", pre.join("\n")) };
            X::new(format!("sort_by(&mut {p}, |{k}| {body})"), Ty::Unit)
        }
        "concat" => {
            let (x, y) = (t.new_name(), t.new_name());
            if let Ty::List(_) = i {
                let ty = t.say(&i);
                return X::new(format!("{{ var {x}: {ty} = []; for {y} in {} {{ append(&mut {x}, {y}); }} {x} }}", a.s), i);
            }
            X::new(format!("join({}, \"\")", a.s), Ty::Str)
        }
        "copy_from_slice" | "clone_from_slice" => {
            if matches!(&*m.receiver, syn::Expr::Index(_)) {
                return t.gap("lending a part of a list to change", s);
            }
            let p = place(t, &m.receiver, &l);
            let x = t.e(arg(0), Some(&l));
            X::new(format!("{p} = {}", x.s), Ty::Unit)
        }
        "split_at" => {
            let k = t.e(arg(0), None).s;
            X::new(format!("({l0}[..{k}], {l0}[{k}..])"), Ty::Tuple(vec![l.clone(), l]))
        }
        "chunks_mut" | "chunks_exact_mut" | "split_at_mut" | "get_mut" | "last_mut" | "first_mut" | "iter_mut" => t.gap("places kept in a value (&mut)", s),
        "binary_search_by" | "binary_search" | "partition_point" => {
            if n != "partition_point" {
                return t.gap("errors", s);
            }
            // the same halving, so that a list that is out of order gives the same answer
            let _ = want;
            t.own("partition_point", s)
        }
        "join" if matches!(i, Ty::Str | Ty::Char) || !t.last => {
            let by = t.e(arg(0), Some(&Ty::Str)).s;
            X::new(format!("join({}, {by})", a.s), Ty::Str)
        }
        "try_into" => t.gap("fixed arrays", s),
        _ => t.own(format!("{n} of a list"), s),
    }
}

fn option(t: &mut Tx, m: &syn::ExprMethodCall, a: X, i: Ty, n: &str, want: Option<&Ty>) -> X {
    let s = m.span();
    let arg = |k: usize| &m.args[k];
    // what a closure makes of the value inside
    let inside = |t: &mut Tx, f: &syn::Expr, want: Option<&Ty>| -> (String, Vec<String>, X) {
        t.scope.push(HashMap::new());
        let mut pre = Vec::new();
        let k = match f {
            syn::Expr::Closure(c) if c.inputs.len() == 1 => match strip(&c.inputs[0]) {
                syn::Pat::Ident(p) if p.mutability.is_none() => t.name(&p.ident, i.clone()),
                _ => t.new_name(),
            },
            _ => t.new_name(),
        };
        let x = t.apply(&mut pre, f, vec![X::new(k.clone(), i.clone())], want);
        let l = listed(t, x.clone());
        t.scope.pop();
        (k, pre, X { s: l, ..x })
    };
    let lines = |pre: &[String]| pre.iter().map(|l| format!("{l}\n")).collect::<String>();
    match n {
        "is_some" | "is_none" => X::new(format!("{n}({})", a.s), Ty::Bool),
        "unwrap" | "expect" => {
            // the last or the i-th item, known to be there
            for (start, end) in [("if is_empty(", ") { None } else { Some(")] {
                if let Some((x, r)) = a.s.strip_prefix(start).and_then(|r| r.split_once(end)) {
                    if a.s.ends_with(") }") && !x.contains(')') {
                        return X::new(r[..r.len() - 3].to_string(), i);
                    }
                }
            }
            X::new(format!("unwrap({})", a.s), i)
        }
        "unwrap_or" | "unwrap_or_default" | "unwrap_or_else" => {
            let mut ty = i.clone();
            let x = match n {
                "unwrap_or" => {
                    let x = t.e(arg(0), (i != Ty::Unknown).then_some(&i));
                    ty.learn(&x.t);
                    listed(t, X { t: ty.clone(), ..x })
                }
                "unwrap_or_default" => match t.zero(&i) {
                    Some(z) => listed(t, X::new(z, i.clone())),
                    None => return t.own("a default of this type", s),
                },
                _ => {
                    let mut pre = Vec::new();
                    t.scope.push(HashMap::new());
                    let x = t.apply(&mut pre, arg(0), Vec::new(), (i != Ty::Unknown).then_some(&i));
                    t.scope.pop();
                    ty.learn(&x.t);
                    let l = listed(t, x);
                    if pre.is_empty() { l } else { format!("{{\n{}\n{l}\n}}", pre.join("\n")) }
                }
            };
            t.learn(&m.receiver, &Ty::Opt(Box::new(ty.clone())));
            X { s: format!("{} ?? {}", a.at(3), if x.contains(' ') && !x.ends_with([')', ']', '}']) { format!("({x})") } else { x }), t: ty, p: 2 }
        }
        "map" => {
            let w = if let Some(Ty::Opt(w)) = want { Some((**w).clone()) } else { None }.filter(|w| *w != Ty::Unknown);
            let (k, pre, x) = inside(t, arg(0), w.as_ref());
            X::new(format!("if let Some({k}) = {} {{\n{}Some({})\n}} else {{ None }}", a.s, lines(&pre), x.s), Ty::Opt(Box::new(x.t)))
        }
        "and_then" => {
            let (k, pre, x) = inside(t, arg(0), want);
            X::new(format!("if let Some({k}) = {} {{\n{}{}\n}} else {{ None }}", a.s, lines(&pre), x.s), x.t)
        }
        "is_some_and" | "is_none_or" => {
            let (k, pre, x) = inside(t, arg(0), Some(&Ty::Bool));
            X::new(format!("if let Some({k}) = {} {{\n{}{}\n}} else {{ {} }}", a.s, lines(&pre), x.s, n == "is_none_or"), Ty::Bool)
        }
        "map_or" => {
            let z = t.e(arg(0), want);
            let w = if crate::translate::open_number(arg(0)) { None } else { Some(z.t.clone()) }.filter(|t| t.known());
            let (k, pre, x) = inside(t, arg(1), w.as_ref().or(want));
            let z = if x.t.known() { t.e(arg(0), Some(&x.t)) } else { z };
            X::new(format!("if let Some({k}) = {} {{\n{}{}\n}} else {{ {} }}", a.s, lines(&pre), x.s, z.s), if x.t.known() { x.t } else { z.t })
        }
        "filter" => {
            let mut pre = Vec::new();
            let v = simple(t, &mut pre, a);
            let (k, p2, x) = inside(t, arg(0), Some(&Ty::Bool));
            wrap(pre, X::new(format!("if let Some({k}) = {} {{\n{}if {} {{ {} }} else {{ None }}\n}} else {{ None }}", v.s, lines(&p2), x.s, format!("Some({k})")), v.t))
        }
        "or" => {
            let mut pre = Vec::new();
            let v = simple(t, &mut pre, a);
            let x = t.e(arg(0), Some(&v.t.clone()));
            wrap(pre, X::new(format!("if is_some({}) {{ {} }} else {{ {} }}", v.s, v.s, x.s), v.t))
        }
        "or_else" => {
            let mut pre = Vec::new();
            let v = simple(t, &mut pre, a);
            let mut p2 = Vec::new();
            t.scope.push(HashMap::new());
            let x = t.apply(&mut p2, arg(0), Vec::new(), Some(&v.t.clone()));
            t.scope.pop();
            wrap(pre, X::new(format!("if is_some({}) {{ {} }} else {{\n{}{}\n}}", v.s, v.s, lines(&p2), x.s), v.t))
        }
        "ok_or" | "ok_or_else" | "context" | "with_context" => t.ok_or(m, a, n, i, want),
        "take" => {
            let p = place(t, &m.receiver, &a.t);
            let k = t.new_name();
            X::new(format!("{{ let {k} = {p}; {p} = None; {k} }}"), a.t)
        }
        "iter" => t.own("an option as an iterator", s),
        "zip" => {
            let mut pre = Vec::new();
            let v = simple(t, &mut pre, a);
            let x = t.e(arg(0), None);
            let x = simple(t, &mut pre, x);
            let Ty::Opt(j) = x.t.clone() else { return t.own("zip of an option", s) };
            wrap(pre, X::new(format!("if is_some({}) && is_some({}) {{ Some((unwrap({}), unwrap({}))) }} else {{ None }}", v.s, x.s, v.s, x.s), Ty::Opt(Box::new(Ty::Tuple(vec![i, *j])))))
        }
        "get_or_insert" | "insert" | "replace" | "get_or_insert_with" => t.gap("places kept in a value (&mut)", s),
        _ => t.own(format!("{n} of an option"), s),
    }
}

impl Tx<'_> {
    /// Methods of numbers, on values that are already written
    pub fn known_method(&mut self, a: X, n: &str, v: Vec<X>, want: Option<&Ty>, s: Span) -> X {
        let _ = want;
        let t = a.t.clone();
        let f = |n: &str| format!("{n}({})", [&a].into_iter().chain(&v).map(|x| x.s.clone()).collect::<Vec<_>>().join(", "));
        if t.float() {
            let wide = t == Ty::F64;
            return match n {
                "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "exp" | "exp2" | "exp_m1" | "ln" | "ln_1p" | "log2" | "sqrt" | "powf" | "hypot" | "abs" | "floor" | "ceil" | "round" | "trunc" | "min" | "max" => X::new(f(n), t),
                "is_finite" => X::new(f(n), Ty::Bool),
                "powi" if !wide && v[0].t.narrow().is_some() && !v[0].s.trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => X::new(format!("powi({}, int({}))", a.s, v[0].s), t),
                "signum" | "fract" | "rem_euclid" | "powi" if !wide => X::new(f(n), t),
                "clamp" => {
                    // of equals and of not-a-number Rust keeps the value, and so does this
                    X::new(f("clamp"), t)
                }
                "to_radians" | "to_degrees" if !wide => X::new(f(n), t),
                "to_bits" if !wide => X::new(format!("u32({})", f("bits")), Ty::Int("u32")),
                "recip" => X { s: format!("{} / {}", if wide { "f64(1.0)" } else { "1.0" }, a.at(8)), t, p: 7 },
                "is_infinite" => {
                    let x = self.new_name();
                    X::new(format!("{{ let {x} = {}; !is_finite({x}) && {x} == {x} }}", a.s), Ty::Bool)
                }
                "is_nan" => X { s: format!("{} != {}", a.at(6), a.at(6)), t: Ty::Bool, p: 5 },
                "is_sign_negative" if !wide => X { s: format!("shr(u32(bits({})), 31) == 1", a.s), t: Ty::Bool, p: 5 },
                "sin_cos" => X::new(format!("(sin({}), cos({}))", a.s, a.s), Ty::Tuple(vec![t.clone(), t])),
                "fract" => X { s: format!("{} - trunc({})", a.at(6), a.s), t, p: 6 },
                // what LLVM makes of a small power
                "powi" if v.first().is_some_and(|k| matches!(k.s.as_str(), "2" | "3" | "4")) => {
                    let (x, y) = (self.new_name(), self.new_name());
                    let last = match v[0].s.as_str() {
                        "2" => format!("{x} * {x}"),
                        "3" => format!("{x} * ({x} * {x})"),
                        _ => format!("{{ let {y} = {x} * {x}; {y} * {y} }}"),
                    };
                    X::new(format!("{{ let {x} = {}; {last} }}", a.s), t)
                }
                "powi" => self.gap("powi of f64", s),
                "signum" | "rem_euclid" => self.gap(&format!("{n} of f64"), s),
                "mul_add" | "cbrt" | "tanh" | "sinh" | "cosh" | "log10" | "copysign" | "log" | "round_ties_even" | "div_euclid" => self.gap(&format!("the maths function {n}"), s),
                "to_bits" | "from_bits" => self.gap("small and wrapping integers", s),
                "total_cmp" | "partial_cmp" => self.gap("orders as values", s),
                "to_radians" => X::new(format!("({} * (f64({:?}) / 180.0))", a.at(7), std::f64::consts::PI), t),
                "to_degrees" => X::new(format!("({} * (180.0 / f64({:?})))", a.at(7), std::f64::consts::PI), t),
                _ => self.own(format!("{n} of a number"), s),
            };
        }
        if t.int() {
            let b = v.first();
            let say = self.say(&t);
            let sign = |op: &str, p: u8| X { s: format!("{} {op} {}", a.at(p), b.unwrap().at(p + 1)), t: t.clone(), p };
            // the text of something that is read twice
            let plain = |x: &X| x.s.chars().all(|c| c.is_alphanumeric() || "_.[]\u{1}\u{2}".contains(c));
            let bits = t.narrow().map_or(64, |n| n.1);
            return match n {
                "min" | "max" | "rem_euclid" | "abs" | "reverse_bits" => X::new(f(n), t),
                "trailing_zeros" => X::new(format!("u32({})", f(n)), Ty::Int("u32")),
                // `clamp` of the library takes plain numbers for int
                "clamp" if t.narrow().is_some() => X::new(format!("min(max({}, {}), {})", a.s, v[0].s, v[1].s), t),
                "clamp" => X::new(f("clamp"), t),
                "wrapping_add" => sign("+", 6),
                "wrapping_sub" => sign("-", 6),
                "wrapping_mul" => sign("*", 7),
                "wrapping_neg" => X { s: format!("0 - {}", a.at(7)), t, p: 6 },
                "rotate_left" | "rotate_right" if b.unwrap().s.parse::<u32>().is_ok_and(|k| k > 0 && k < bits) && t.unsigned() => {
                    let k: u32 = b.unwrap().s.parse().unwrap();
                    let k = if n == "rotate_left" { k } else { bits - k };
                    let x = self.new_name();
                    X::new(format!("{{ let {x} = {}; bit_or(shl({x}, {k}), shr({x}, {})) }}", a.s, bits - k), t)
                }
                "saturating_sub" if t.unsigned() && bits < 64 => X::new(format!("{say}(max(int({}) - int({}), 0))", a.s, b.unwrap().s), t),
                "saturating_sub" if t.unsigned() => X::new(format!("max({} - {}, 0)", a.at(6), b.unwrap().at(7)), t),
                "saturating_add" | "saturating_mul" if t.unsigned() && bits < 64 => X::new(format!("{say}(min(int({}) {} int({}), {}))", a.s, if n.ends_with("add") { "+" } else { "*" }, b.unwrap().s, (1u64 << bits) - 1), t),
                "saturating_add" if bits == 64 => sign("+", 6),
                "saturating_mul" if bits == 64 => sign("*", 7),
                "checked_sub" if t.unsigned() && plain(&a) => X::new(format!("if {} >= {} {{ Some({} - {}) }} else {{ None }}", a.at(6), b.unwrap().at(6), a.at(6), b.unwrap().at(7)), Ty::Opt(Box::new(t))),
                "checked_div" => X::new(format!("if {} == 0 {{ None }} else {{ Some({} / {}) }}", b.unwrap().at(6), a.at(7), b.unwrap().at(8)), Ty::Opt(Box::new(t))),
                "abs_diff" => X::new(format!("(max({}, {}) - min({}, {}))", a.s, b.unwrap().s, a.s, b.unwrap().s), t),
                "unsigned_abs" => X::new(if bits == 64 { f("abs") } else { format!("u32({})", f("abs")) }, Ty::Int(if bits == 64 { "u64" } else { "u32" })),
                "div_euclid" => {
                    let (x, y) = (self.new_name(), self.new_name());
                    X::new(format!("{{ let {x} = {}; let {y} = {}; ({x} - rem_euclid({x}, {y})) / {y} }}", a.s, b.unwrap().s), t)
                }
                "div_ceil" => X { s: format!("({} + {} - 1) / {}", a.at(6), b.unwrap().at(6), b.unwrap().at(8)), t, p: 7 },
                "is_multiple_of" => X { s: format!("{} % {} == 0", a.at(7), b.unwrap().at(8)), t: Ty::Bool, p: 5 },
                "is_power_of_two" => {
                    let x = &a.s;
                    X { s: format!("{} > 0 && bit_and({x}, {} - 1) == 0", a.at(6), a.at(6)), t: Ty::Bool, p: 4 }
                }
                "signum" => X::new(format!("min(max({}, -1), 1)", a.s), t),
                "pow" => {
                    let (k, i) = (self.new_name(), self.new_name());
                    X::new(format!("{{ var {k}: {say} = 1; for {i} in 0..int({}) {{ {k} *= {}; }} {k} }}", b.unwrap().s, a.at(8)), t)
                }
                "leading_zeros" | "count_ones" | "to_le_bytes" | "wrapping_shl" | "rotate_left" | "rotate_right" | "ilog2" | "isqrt" => self.gap("more functions of bits", s),
                "cmp" | "partial_cmp" => self.gap("orders as values", s),
                _ => self.own(format!("{n} of an integer"), s),
            };
        }
        if t == Ty::Bool && n == "then_some" {
            let x = v[0].clone();
            let l = listed(self, x.clone());
            return X::new(format!("if {} {{ Some({l}) }} else {{ None }}", a.s), Ty::Opt(Box::new(x.t)));
        }
        if let Ty::List(_) = t {
            if n == "len" || n == "is_empty" {
                return X::new(f(n), if n == "len" { Ty::Int("usize") } else { Ty::Bool });
            }
        }
        if n == "clone" || n == "to_vec" {
            return a;
        }
        if t == Ty::Unknown && !self.last {
            return X::new("?", Ty::Unknown);
        }
        self.own(format!("the method {n}"), s)
    }
}
