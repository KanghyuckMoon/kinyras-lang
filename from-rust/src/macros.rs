//! Unfolds `macro_rules!` that a file declares for itself: enough of it for macros that make structs or shorten an expression.
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree as T};
use std::collections::HashMap;

#[derive(Default)]
pub struct Rules(HashMap<String, Vec<(Vec<T>, TokenStream)>>);

/// What a `$name` stands for. Inside `$( .. )*` one for every round
#[derive(Clone)]
enum Got {
    One(TokenStream),
    Many(Vec<HashMap<String, Got>>),
}
type Names = HashMap<String, Got>;

fn is(t: Option<&T>, c: char) -> bool {
    matches!(t, Some(T::Punct(p)) if p.as_char() == c)
}

/// How a fragment is read off the front
fn fragment(kind: &str, from: &[T]) -> Option<(TokenStream, usize)> {
    use syn::parse::{ParseStream, Parser};
    let all: TokenStream = from.iter().cloned().collect();
    let count = |t: TokenStream| t.into_iter().count();
    let total = from.len();
    macro_rules! read {
        ($t:ty) => {
            (|s: ParseStream| Ok((s.parse::<$t>()?, s.parse::<TokenStream>()?))).parse2(all).ok().map(|(_, rest)| total - count(rest))
        };
    }
    let n = match kind {
        "ident" => matches!(from.first(), Some(T::Ident(_))).then_some(1),
        "tt" => (!from.is_empty()).then_some(1),
        "expr" => read!(syn::Expr),
        "ty" => read!(syn::Type),
        "literal" => read!(syn::Lit),
        "path" => read!(syn::Path),
        _ => None,
    }?;
    Some((from[..n].iter().cloned().collect(), n))
}

fn fit(rule: &[T], mut from: &[T], names: &mut Names) -> Option<usize> {
    let whole = from.len();
    let mut r = 0;
    while r < rule.len() {
        if is(rule.get(r), '$') {
            match &rule[r + 1] {
                T::Ident(n) => {
                    let T::Ident(kind) = rule.get(r + 3)? else { return None };
                    let (t, k) = fragment(&kind.to_string(), from)?;
                    names.insert(n.to_string(), Got::One(t));
                    from = &from[k..];
                    r += 4;
                }
                T::Group(g) => {
                    let inside: Vec<T> = g.stream().into_iter().collect();
                    let mut k = r + 2;
                    let between = if ['*', '+', '?'].iter().any(|c| is(rule.get(k), *c)) { None } else { k += 1; Some(rule[k - 1].to_string()) };
                    let mut rounds = Vec::new();
                    loop {
                        if from.is_empty() {
                            break;
                        }
                        let mut rest = from;
                        if let (Some(b), true) = (&between, !rounds.is_empty()) {
                            if from[0].to_string() != *b {
                                break;
                            }
                            rest = &from[1..];
                        }
                        let mut m = Names::new();
                        let Some(n) = fit(&inside, rest, &mut m) else { break };
                        rounds.push(m);
                        from = &rest[n..];
                    }
                    names.insert(format!("({}", inside.iter().map(|t| t.to_string()).collect::<String>()), Got::Many(rounds));
                    r = k + 1;
                }
                _ => return None,
            }
            continue;
        }
        match (&rule[r], from.first()?) {
            (T::Group(a), T::Group(b)) if a.delimiter() == b.delimiter() => {
                let (a, b): (Vec<T>, Vec<T>) = (a.stream().into_iter().collect(), b.stream().into_iter().collect());
                if fit(&a, &b, names)? != b.len() {
                    return None;
                }
            }
            (a, b) if a.to_string() == b.to_string() => {}
            _ => return None,
        }
        from = &from[1..];
        r += 1;
    }
    Some(whole - from.len())
}

fn fill(body: TokenStream, names: &Names) -> Option<TokenStream> {
    let v: Vec<T> = body.into_iter().collect();
    let mut o = Vec::new();
    let mut k = 0;
    while k < v.len() {
        match &v[k] {
            T::Punct(p) if p.as_char() == '$' => match v.get(k + 1)? {
                T::Ident(n) => {
                    let Got::One(t) = names.get(&n.to_string())? else { return None };
                    // one unit, whatever stands around it
                    let one = t.clone().into_iter().count() == 1;
                    if one { o.extend(t.clone()) } else { o.push(T::Group(Group::new(Delimiter::None, t.clone()))) }
                    k += 2;
                }
                T::Group(g) => {
                    let mut e = k + 2;
                    let between = if is(v.get(e), '*') || is(v.get(e), '+') || is(v.get(e), '?') { None } else { e += 1; Some(v[e - 1].clone()) };
                    // the repetition whose names are used here
                    let text = g.stream().to_string();
                    let rounds = names.values().find_map(|g| match g {
                        Got::Many(r) if r.first().is_none_or(|m| m.keys().any(|n| text.contains(&format!("$ {n}")) || text.contains(&format!("${n}")))) => Some(r),
                        _ => None,
                    })?;
                    for (i, m) in rounds.iter().enumerate() {
                        if let (Some(b), true) = (&between, i > 0) {
                            o.push(b.clone());
                        }
                        let mut all = names.clone();
                        all.extend(m.clone());
                        o.extend(fill(g.stream(), &all)?);
                    }
                    k = e + 1;
                }
                _ => return None,
            },
            T::Group(g) => {
                let mut n = Group::new(g.delimiter(), fill(g.stream(), names)?);
                n.set_span(g.span());
                o.push(T::Group(n));
                k += 1;
            }
            t => {
                o.push(t.clone());
                k += 1;
            }
        }
    }
    Some(o.into_iter().collect())
}

impl Rules {
    pub fn learn(&mut self, m: &syn::ItemMacro) {
        let Some(name) = &m.ident else { return };
        let v: Vec<T> = m.mac.tokens.clone().into_iter().collect();
        let mut rules = Vec::new();
        for r in v.split(|t| is(Some(t), ';')) {
            if let [T::Group(a), _, _, T::Group(b)] = r {
                rules.push((a.stream().into_iter().collect(), b.stream()));
            }
        }
        self.0.insert(name.to_string(), rules);
    }
    pub fn unfold(&self, name: &str, given: TokenStream) -> Option<TokenStream> {
        let given: Vec<T> = given.into_iter().collect();
        self.0.get(name)?.iter().find_map(|(rule, body)| {
            let mut names = Names::new();
            (fit(rule, &given, &mut names)? == given.len()).then(|| fill(body.clone(), &names))?
        })
    }
}
