//! Places in Rust where another way of computing would probably be faster. It only reads the source: nothing is run, so a mark is
//! a question for whoever knows the code, never a result.
//!
//! The causes are those that made computations several times faster when they were rewritten by hand:
//! - `again`: the same value is worked out more than once
//! - `scan`: everything is looked at, most of it for nothing
//! - `alloc`: new memory for every step
//! - `layout`: rows that are lists of their own, or one list walked once for every axis
//! - `core`: a long loop on one core
//! - `sort`: a whole sort for a few places of it
use crate::world::{Id, What, World};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, Pat};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub id: Id,
    pub line: usize,
    pub kind: &'static str,
    pub say: String,
    /// How many loops are known to be around it
    pub deep: usize,
}

const EACH: &[&str] = &["map", "for_each", "filter", "filter_map", "flat_map", "fold", "any", "all", "find", "find_map", "position", "min_by", "max_by", "min_by_key", "max_by_key", "map_while", "take_while", "skip_while", "retain", "try_for_each", "scan", "partition", "inspect", "for_each_init", "map_init", "reduce", "try_fold"];
const SORTS: &[&str] = &["sort_by", "sort_unstable_by", "min_by", "max_by", "par_sort_by", "par_sort_unstable_by"];
const MATHS: &[&str] = &["sin", "cos", "tan", "sin_cos", "asin", "acos", "atan", "atan2", "exp", "exp2", "ln", "log2", "log10", "powf", "sqrt", "hypot", "cbrt", "tanh"];
const CHANGES: &[&str] = &["push", "extend", "extend_from_slice", "insert", "iter_mut", "par_iter_mut", "sort", "sort_by", "sort_unstable", "sort_unstable_by", "clear", "pop", "swap", "remove", "retain", "truncate", "drain", "fill", "resize", "chunks_mut", "chunks_exact_mut", "par_chunks_mut", "append", "reverse", "dedup", "get_mut", "last_mut", "take", "next", "copy_from_slice"];

/// Names of the standard library: a method of the workspace with such a name is only meant where the type is known
const KNOWN: &[&str] = &["new", "len", "max", "min", "zip", "join", "clamp", "abs", "get", "get_mut", "insert", "iter", "next", "take", "sum", "count", "last", "first", "find", "map", "filter", "fold", "push", "pop", "clear", "contains", "extend", "clone", "cmp", "eq", "from", "into", "default", "index", "add", "sub", "mul", "div", "neg", "fmt", "hash", "finish", "write", "read", "to_vec", "is_empty", "any", "all", "copied", "rev", "step_by", "parse", "split", "trim", "path", "name", "load", "store", "lock", "round", "floor", "swap", "remove", "position", "flush", "update", "begin", "end", "open", "exists", "unwrap", "send", "wait", "with", "set", "id", "kind", "scale", "dot", "length", "normalize", "at", "then", "raw", "get_or_insert_with"];

fn text(t: impl ToTokens) -> String {
    t.to_token_stream().to_string()
}
/// The names on the left of `=`
fn roots(e: &Expr) -> Vec<String> {
    match e {
        Expr::Tuple(t) => t.elems.iter().flat_map(roots).collect(),
        Expr::Array(t) => t.elems.iter().flat_map(roots).collect(),
        e => root(e).into_iter().collect(),
    }
}
/// `a . b [ i ]` → `a`
fn root(e: &Expr) -> Option<String> {
    match e {
        Expr::Path(p) => p.path.get_ident().map(|i| i.to_string()),
        Expr::Field(f) => root(&f.base),
        Expr::Index(f) => root(&f.expr),
        Expr::MethodCall(f) => root(&f.receiver),
        Expr::Unary(f) => root(&f.expr),
        Expr::Paren(f) => root(&f.expr),
        Expr::Reference(f) => root(&f.expr),
        _ => None,
    }
}
fn pats(p: &Pat, out: &mut HashSet<String>) {
    struct N<'b>(&'b mut HashSet<String>);
    impl<'a> Visit<'a> for N<'_> {
        fn visit_pat_ident(&mut self, i: &'a syn::PatIdent) {
            self.0.insert(i.ident.to_string());
            visit::visit_pat_ident(self, i);
        }
    }
    N(out).visit_pat(p);
}
/// Names that are made or changed somewhere inside
#[derive(Default)]
struct Moves(HashSet<String>);
impl<'a> Visit<'a> for Moves {
    fn visit_pat(&mut self, p: &'a Pat) {
        pats(p, &mut self.0);
    }
    fn visit_expr_assign(&mut self, a: &'a syn::ExprAssign) {
        self.0.extend(roots(&a.left));
        visit::visit_expr_assign(self, a);
    }
    fn visit_expr_binary(&mut self, a: &'a syn::ExprBinary) {
        if text(a.op).ends_with('=') && !matches!(a.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_) | syn::BinOp::Le(_) | syn::BinOp::Ge(_)) {
            self.0.extend(roots(&a.left));
        }
        visit::visit_expr_binary(self, a);
    }
    fn visit_expr_reference(&mut self, a: &'a syn::ExprReference) {
        if a.mutability.is_some() {
            self.0.extend(root(&a.expr));
        }
        visit::visit_expr_reference(self, a);
    }
    fn visit_expr_method_call(&mut self, m: &'a syn::ExprMethodCall) {
        if CHANGES.contains(&m.method.to_string().as_str()) {
            self.0.extend(root(&m.receiver));
        }
        visit::visit_expr_method_call(self, m);
    }
}
/// Which names come from which
#[derive(Default)]
struct Flow {
    from: Vec<(HashSet<String>, HashSet<String>)>,
    /// changed, and made inside
    changed: HashSet<String>,
    made: HashSet<String>,
}
impl Flow {
    fn pat(&mut self, p: &Pat, from: HashSet<String>) {
        let mut n = HashSet::new();
        pats(p, &mut n);
        self.made.extend(n.iter().cloned());
        self.from.push((n, from));
    }
    /// All names whose value may differ from round to round
    fn stained(mut self, mut s: HashSet<String>) -> HashSet<String> {
        s.extend(self.changed.difference(&self.made).cloned());
        loop {
            let n = s.len();
            for (to, from) in &mut self.from {
                if !from.is_disjoint(&s) {
                    s.extend(to.drain());
                }
            }
            if s.len() == n {
                return s;
            }
        }
    }
}
impl<'a> Visit<'a> for Flow {
    fn visit_local(&mut self, l: &'a syn::Local) {
        self.pat(&l.pat, l.init.as_ref().map(|i| names(&i.expr)).unwrap_or_default());
        visit::visit_local(self, l);
    }
    fn visit_expr_for_loop(&mut self, f: &'a syn::ExprForLoop) {
        self.pat(&f.pat, names(&f.expr));
        visit::visit_expr_for_loop(self, f);
    }
    fn visit_expr_let(&mut self, f: &'a syn::ExprLet) {
        self.pat(&f.pat, names(&f.expr));
        visit::visit_expr_let(self, f);
    }
    fn visit_expr_match(&mut self, f: &'a syn::ExprMatch) {
        f.arms.iter().for_each(|a| self.pat(&a.pat, names(&f.expr)));
        visit::visit_expr_match(self, f);
    }
    fn visit_expr_assign(&mut self, a: &'a syn::ExprAssign) {
        self.pat_free(&a.left, names(&a.right));
        visit::visit_expr_assign(self, a);
    }
    fn visit_expr_binary(&mut self, a: &'a syn::ExprBinary) {
        if text(a.op).ends_with('=') && !matches!(a.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_) | syn::BinOp::Le(_) | syn::BinOp::Ge(_)) {
            self.pat_free(&a.left, names(&a.right));
        }
        visit::visit_expr_binary(self, a);
    }
    fn visit_expr_reference(&mut self, a: &'a syn::ExprReference) {
        if a.mutability.is_some() {
            self.changed.extend(root(&a.expr));
        }
        visit::visit_expr_reference(self, a);
    }
    fn visit_expr_method_call(&mut self, m: &'a syn::ExprMethodCall) {
        let mut from = names(&m.receiver);
        m.args.iter().filter(|a| !matches!(a, Expr::Closure(_))).for_each(|a| from.extend(names(a)));
        if CHANGES.contains(&m.method.to_string().as_str()) {
            self.pat_free(&m.receiver, from.clone());
        }
        for a in &m.args {
            if let Expr::Closure(c) = a {
                c.inputs.iter().for_each(|p| self.pat(p, from.clone()));
            }
        }
        visit::visit_expr_method_call(self, m);
    }
}
impl Flow {
    fn pat_free(&mut self, to: &Expr, from: HashSet<String>) {
        for r in roots(to) {
            self.changed.insert(r.clone());
            self.from.push((HashSet::from([r]), from.clone()));
        }
    }
}
/// Names in the tokens of a macro, also those within a format string
fn words(t: proc_macro2::TokenStream, out: &mut HashSet<String>) {
    for t in t {
        match t {
            proc_macro2::TokenTree::Ident(i) => {
                out.insert(i.to_string());
            }
            proc_macro2::TokenTree::Group(g) => words(g.stream(), out),
            proc_macro2::TokenTree::Literal(l) => {
                let l = l.to_string();
                out.extend(l.split('{').skip(1).map(|x| x.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>()).filter(|n| !n.is_empty()));
            }
            _ => {}
        }
    }
}
#[derive(Default)]
struct Names(HashSet<String>);
impl<'a> Visit<'a> for Names {
    fn visit_expr_path(&mut self, p: &'a syn::ExprPath) {
        if let Some(i) = p.path.get_ident() {
            self.0.insert(i.to_string());
        }
    }
    fn visit_macro(&mut self, m: &'a syn::Macro) {
        words(m.tokens.clone(), &mut self.0);
    }
}
fn names(e: &Expr) -> HashSet<String> {
    let mut n = Names::default();
    n.visit_expr(e);
    n.0
}

/// A `for`, or an iterator that calls a closure
struct Loop {
    line: usize,
    moves: HashSet<String>,
    /// Names whose value may differ from round to round
    stained: HashSet<String>,
    /// At most 16 rounds by its own text
    small: bool,
    par: bool,
    /// What its rounds change is not read by them, so far as the text tells
    free: bool,
    /// Names made inside
    inside: HashSet<String>,
    /// It counts through axes: `for c in 0..3`
    axis: bool,
    /// What it walks over
    over: String,
}
/// Something called, with the loops it stands in
#[derive(Clone)]
struct Call {
    to: Id,
    line: usize,
    /// receiver first
    args: Vec<String>,
    /// loops around it that are not small, and whether one of them runs on all cores
    deep: usize,
    /// the line of the outermost loop, where that is long
    outer: Option<usize>,
    par: bool,
    /// the receiver does not change in the innermost loop
    same_self: bool,
}
#[derive(Default)]
struct Seen {
    params: Vec<String>,
    calls: Vec<Call>,
    cost: usize,
    loops: bool,
    marks: Vec<Mark>,
    /// `(line, over)` of loops over a whole list that keep little of it, outside of any other loop
    scans: Vec<(usize, String)>,
    /// calls that need nothing but `self`: `(line, to)`
    of_self: Vec<(usize, Id)>,
    par: bool,
    free: BTreeSet<usize>,
    /// outermost long loops with another inside: `(line, may be cut in parts)`
    long: Vec<(usize, bool)>,
    /// the most loops within each other
    most: usize,
    /// it rounds a place down to a cell, and asks for a random number on this line
    floors: bool,
    hashes: usize,
}

struct Walk<'a> {
    w: &'a World,
    id: Id,
    /// functions inside `impl` by name
    by: &'a HashMap<String, Vec<Id>>,
    loops: Vec<Loop>,
    s: Seen,
    asked: HashMap<String, usize>,
    sorted: Vec<(String, usize)>,
    row_said: HashSet<String>,
    closures: HashMap<String, usize>,
    /// Names of short lists written out in place
    few: HashSet<String>,
}

fn count(t: proc_macro2::TokenStream, n: &str) -> usize {
    t.into_iter().map(|t| match t {
        proc_macro2::TokenTree::Ident(i) => usize::from(i == n),
        proc_macro2::TokenTree::Group(g) => count(g.stream(), n),
        _ => 0,
    }).sum()
}
/// Every name from outside that a round changes is only written, and no round leaves the loop
fn free(p: Option<&Pat>, body: &Expr) -> bool {
    struct Outer(HashSet<String>, HashMap<String, usize>, bool, bool);
    impl<'a> Visit<'a> for Outer {
        fn visit_pat(&mut self, p: &'a Pat) {
            pats(p, &mut self.0);
        }
        fn visit_expr_assign(&mut self, a: &'a syn::ExprAssign) {
            // a plain value handed on to the next round
            roots(&a.left).into_iter().for_each(|r| *self.1.entry(r).or_default() += if matches!(&*a.left, Expr::Index(_)) { 1 } else { 0 });
            visit::visit_expr_assign(self, a);
        }
        fn visit_expr_binary(&mut self, a: &'a syn::ExprBinary) {
            if text(a.op).ends_with('=') && !matches!(a.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_) | syn::BinOp::Le(_) | syn::BinOp::Ge(_)) {
                roots(&a.left).into_iter().for_each(|r| *self.1.entry(r).or_default() += 1);
            }
            visit::visit_expr_binary(self, a);
        }
        fn visit_expr_reference(&mut self, a: &'a syn::ExprReference) {
            if a.mutability.is_some() {
                root(&a.expr).into_iter().for_each(|r| *self.1.entry(r).or_default() += 0);
            }
            visit::visit_expr_reference(self, a);
        }
        fn visit_expr_method_call(&mut self, m: &'a syn::ExprMethodCall) {
            if CHANGES.contains(&m.method.to_string().as_str()) {
                root(&m.receiver).into_iter().for_each(|r| *self.1.entry(r).or_default() += 1);
            }
            visit::visit_expr_method_call(self, m);
        }
        fn visit_expr_break(&mut self, _: &'a syn::ExprBreak) {
            self.2 = true;
        }
        // a loop inside may stop as it likes
        fn visit_expr_while(&mut self, w: &'a syn::ExprWhile) {
            let was = self.2;
            visit::visit_expr_while(self, w);
            self.2 = was;
        }
        fn visit_expr_for_loop(&mut self, w: &'a syn::ExprForLoop) {
            let was = self.2;
            visit::visit_expr_for_loop(self, w);
            self.2 = was;
        }
        fn visit_expr_return(&mut self, _: &'a syn::ExprReturn) {
            self.3 = true;
        }
    }
    let mut o = Outer(HashSet::new(), HashMap::new(), false, false);
    p.into_iter().for_each(|p| pats(p, &mut o.0));
    o.visit_expr(body);
    !o.2 && !o.3 && o.1.iter().filter(|x| !o.0.contains(x.0)).all(|(n, w)| *w > 0 && count(body.to_token_stream(), n) == *w)
}
/// `[ c ]` somewhere in the body, for `c` of the loop
fn first_is_index(p: Option<&Pat>, body: &Expr) -> bool {
    matches!(p, Some(Pat::Ident(i)) if text(body).contains(&format!("[ {} ]", i.ident)) || text(body).contains(&format!("[{}]", i.ident)))
}
fn small(e: &Expr) -> bool {
    match e {
        Expr::Range(r) => {
            let n = |e: &Option<Box<Expr>>| e.as_ref().map_or(Some(0), |e| text(e).trim_end_matches(|c: char| c.is_ascii_alphabetic()).replace([' ', '_'], "").parse::<i64>().ok());
            matches!((n(&r.start), n(&r.end)), (Some(a), Some(b)) if r.end.is_some() && b - a <= 16)
        }
        Expr::Array(a) => a.elems.len() <= 16,
        Expr::Paren(p) => small(&p.expr),
        Expr::Reference(p) => small(&p.expr),
        Expr::MethodCall(m) => small(&m.receiver),
        _ => false,
    }
}
/// What an iterator starts from: `self.a.iter().enumerate()` → `self . a`
fn source(e: &Expr) -> &Expr {
    match e {
        Expr::MethodCall(m) => source(&m.receiver),
        Expr::Reference(r) => source(&r.expr),
        Expr::Paren(p) => source(&p.expr),
        e => e,
    }
}
fn walks(e: &Expr) -> bool {
    let t = text(e);
    [". iter (", "iter_mut (", "into_iter (", "into_par_iter (", ". windows (", "chunks", "zip (", ". flatten (", ". keys (", ". values ("].iter().any(|x| t.contains(x)) || matches!(source(e), Expr::Range(_))
}

impl<'a> Walk<'a> {
    fn big(&self) -> usize {
        self.loops.iter().filter(|l| !l.small).count()
    }
    fn mark(&mut self, line: usize, kind: &'static str, say: String) {
        let deep = self.big();
        self.s.marks.push(Mark { id: self.id, line, kind, say, deep });
    }
    fn over(&mut self, l: Loop, body: impl FnOnce(&mut Self)) {
        if self.big() == 1 && !l.small && self.loops.iter().all(|l| !l.par) && !l.par {
            let o = self.loops.iter().find(|l| !l.small).unwrap();
            let (line, free) = (o.line, o.free);
            if free && !self.s.long.iter().any(|x| x.0 == line) {
                self.s.long.push((line, true));
            }
        }
        self.s.par |= l.par;
        if let Some(o) = self.loops.last() {
            // the same list, once for every axis
            if o.axis && !l.small && l.over.chars().next().is_some_and(char::is_lowercase) && !l.over.contains(['(', '.', '[']) && !o.moves.contains(&l.over) {
                let say = format!("`{}` is walked again in every round of the short loop on line {}: walk it once and do all rounds for each item", l.over, o.line);
                self.mark(l.line, "layout", say);
            }
        }
        if l.free {
            self.s.free.insert(l.line);
        }
        self.s.loops |= !l.small;
        let at = self.s.calls.len();
        let (line, moves_in) = (l.line, l.free.then(|| l.inside.clone()));
        self.loops.push(l);
        self.s.most = self.s.most.max(self.big());
        body(self);
        self.loops.pop();
        if let Some(inside) = moves_in {
            let bad = self.s.calls[at..].iter().any(|c| {
                let sig = match &self.w.items[c.to].what {
                    What::Fn(f) => &f.sig,
                    What::Method { f, .. } => &f.sig,
                    _ => return false,
                };
                sig.inputs.iter().zip(&c.args).any(|(p, a)| {
                    let own = a.trim_start_matches("mut ").split(' ').next().is_some_and(|n| inside.contains(n));
                    !own && match p {
                        syn::FnArg::Receiver(r) => r.mutability.is_some(),
                        syn::FnArg::Typed(t) => matches!(&*t.ty, syn::Type::Reference(r) if r.mutability.is_some()),
                    }
                })
            });
            if bad {
                self.s.free.remove(&line);
                self.s.long.retain(|x| x.0 != line);
            }
        }
    }
    fn make(&self, line: usize, over: &Expr, pat: Option<&Pat>, body: &Expr) -> Loop {
        let mut m = Moves::default();
        if let Some(p) = pat {
            pats(p, &mut m.0);
        }
        m.visit_expr(body);
        let mut first = HashSet::new();
        if let Some(p) = pat {
            pats(p, &mut first);
        }
        let mut f = Flow::default();
        f.visit_expr(body);
        let inside = f.made.iter().chain(&first).cloned().collect();
        Loop { line, moves: m.0, stained: f.stained(first), small: small(over), free: free(pat, body), inside, axis: small(over) && matches!(source(over), Expr::Range(_)) && first_is_index(pat, body), par: text(over).contains("par_"), over: text(source(over)) }
    }
    /// Which function a call means
    fn target(&self, e: &Expr) -> Option<Id> {
        match e {
            Expr::Call(c) => {
                let Expr::Path(p) = &*c.func else { return None };
                let v: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
                let at = &self.w.items[self.id].at;
                self.w.item(at, &v, |w| matches!(w, What::Fn(_))).or_else(|| {
                    let (last, of) = v.split_last()?;
                    let me = &self.w.items[self.id].what;
                    let o = if of == ["Self"] {
                        if let What::Method { owner, .. } = me { self.named(self.id, owner)? } else { return None }
                    } else if of.is_empty() {
                        return None;
                    } else {
                        self.w.item(at, of, |w| matches!(w, What::Struct(_) | What::Enum(_)))?
                    };
                    self.w.methods.get(&(o, last.clone()))?.first().copied()
                })
            }
            Expr::MethodCall(m) => {
                let n = m.method.to_string();
                match self.shape(&m.receiver) {
                    Some(o) => self.w.methods.get(&(o, n))?.first().copied(),
                    None => self.method(&n),
                }
            }
            _ => None,
        }
    }
    /// The struct or enum of an expression, as far as parameters and fields tell
    fn shape(&self, e: &Expr) -> Option<Id> {
        let at = |id: Id, t: &syn::Type| self.named(id, t);
        match e {
            Expr::Path(p) => {
                let n = p.path.get_ident()?.to_string();
                match &self.w.items[self.id].what {
                    What::Method { owner, .. } if n == "self" => at(self.id, owner),
                    What::Fn(f) => f.sig.inputs.iter().find_map(|a| if let syn::FnArg::Typed(t) = a { (text(&t.pat) == n).then_some(&*t.ty) } else { None }).and_then(|t| at(self.id, t)),
                    What::Method { f, .. } => f.sig.inputs.iter().find_map(|a| if let syn::FnArg::Typed(t) = a { (text(&t.pat) == n).then_some(&*t.ty) } else { None }).and_then(|t| at(self.id, t)),
                    _ => None,
                }
            }
            Expr::Field(f) => {
                let o = self.shape(&f.base)?;
                at(o, self.field(o, &text(&f.member))?)
            }
            Expr::Paren(p) => self.shape(&p.expr),
            Expr::Reference(p) => self.shape(&p.expr),
            Expr::Unary(p) => self.shape(&p.expr),
            _ => None,
        }
    }
    fn field(&self, o: Id, n: &str) -> Option<&syn::Type> {
        let What::Struct(s) = &self.w.items[o].what else { return None };
        s.fields.iter().find(|f| f.ident.as_ref().is_some_and(|i| i == n)).map(|f| &f.ty)
    }
    fn named(&self, id: Id, t: &syn::Type) -> Option<Id> {
        match t {
            syn::Type::Reference(r) => self.named(id, &r.elem),
            syn::Type::Path(p) => {
                let v: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
                self.w.item(&self.w.items[id].at, &v, |w| matches!(w, What::Struct(_) | What::Enum(_)))
            }
            _ => None,
        }
    }
    fn method(&self, n: &str) -> Option<Id> {
        if KNOWN.contains(&n) {
            return None;
        }
        let v = self.by.get(n)?;
        let me = &self.w.items[self.id];
        let near: Vec<Id> = v.iter().copied().filter(|i| self.w.items[*i].file == me.file).collect();
        match (&near[..], &v[..]) {
            ([one], _) | ([], [one]) => Some(*one),
            _ => None,
        }
    }
    fn call(&mut self, e: &Expr, args: Vec<&Expr>) {
        let Some(to) = self.target(e) else { return };
        let acts = match &self.w.items[to].what {
            What::Fn(f) => acts(&f.sig),
            What::Method { f, .. } => acts(&f.sig),
            _ => false,
        };
        let line = e.span().start().line;
        let used = names(e);
        let last = self.loops.last();
        let same_self = last.is_none_or(|l| args.first().and_then(|a| root(a)).is_some_and(|r| !l.moves.contains(&r)));
        let args: Vec<String> = args.iter().map(|a| text(a).trim_start_matches("& ").to_string()).collect();
        // nothing in it changes from round to round
        if acts {
        } else if let Some(l) = self.loops.iter().rev().take_while(|l| used.is_disjoint(&l.moves)).filter(|l| !l.small).last() {
            let say = format!("`{}` is the same in every round of the loop on line {}: work it out once before it", brief(e), l.line);
            self.s.marks.push(Mark { id: to, line, kind: "again", say, deep: self.big() });
        } else if let Some(k) = self.loops.iter().position(|l| !l.small && used.is_disjoint(&l.stained)).filter(|k| !used.is_empty() && self.loops[k + 1..].iter().any(|l| !l.small)) {
            let (l, i) = (&self.loops[k], self.loops[k + 1..].iter().find(|l| !l.small).unwrap());
            let say = format!("`{}` gives the same for each item of the loop on line {}, in every round of the loop on line {}: work it out once for each item and keep the list", brief(e), i.line, l.line);
            self.s.marks.push(Mark { id: to, line, kind: "again", say, deep: self.big() });
        }
        if !acts && !used.is_empty() && used.iter().all(|n| n == "self" || n.chars().next().is_some_and(char::is_uppercase)) {
            self.s.of_self.push((line, to));
        }
        *self.asked.entry(text(e)).or_default() += 1;
        self.s.calls.push(Call { to, line, args, deep: self.big(), outer: self.loops.iter().find(|l| !l.small).map(|l| l.line), par: self.loops.iter().any(|l| l.par), same_self });
        self.s.cost += 4;
    }
}
/// It is called for what it does, not for what it gives
fn acts(s: &syn::Signature) -> bool {
    matches!(s.output, syn::ReturnType::Default) || s.inputs.iter().any(|a| match a {
        syn::FnArg::Receiver(r) => r.mutability.is_some(),
        syn::FnArg::Typed(t) => matches!(&*t.ty, syn::Type::Reference(r) if r.mutability.is_some()),
    })
}
fn brief(e: impl ToTokens) -> String {
    let s = text(e).replace(" . ", ".").replace(" (", "(").replace("( ", "(").replace(" )", ")").replace(" ,", ",").replace("& ", "&").replace(" :: ", "::");
    if s.chars().count() > 70 { s.chars().take(67).collect::<String>() + "..." } else { s }
}
/// It works out how far, how alike: more than looking at a field
fn measures(t: &str) -> bool {
    // `*` between two values, not the one that looks through a reference
    let times = t.match_indices(" * ").any(|(i, _)| t[..i].ends_with(|c: char| c.is_alphanumeric() || c == ')' || c == ']'));
    times || [" - ", "length", "len (", "dist", "dot (", "hypot", "near"].iter().any(|x| t.contains(x))
}
fn compares(t: &str) -> bool {
    [" < ", " > ", " <= ", " >= "].iter().any(|x| t.contains(x))
}

impl<'b> Visit<'b> for Walk<'_> {
    fn visit_item(&mut self, _: &'b syn::Item) {}
    fn visit_local(&mut self, l: &'b syn::Local) {
        if let (Pat::Ident(p), Some(i)) = (&l.pat, &l.init) {
            if matches!(&*i.expr, Expr::Array(_)) {
                self.few.insert(p.ident.to_string());
            }
            if let Expr::Closure(c) = &*i.expr {
                let t = text(&c.body);
                if t.contains("vec ! [") && t.contains(" ; ") {
                    self.closures.insert(p.ident.to_string(), c.span().start().line);
                }
            }
        }
        visit::visit_local(self, l);
    }
    fn visit_expr_for_loop(&mut self, f: &'b syn::ExprForLoop) {
        self.visit_expr(&f.expr);
        let line = f.for_token.span.start().line;
        let body = Expr::Block(syn::ExprBlock { attrs: Vec::new(), label: None, block: f.body.clone() });
        let l = self.make(line, &f.expr, Some(&f.pat), &body);
        // everything is looked at, and little of it is used
        if !l.small && f.body.stmts.len() == 1 && !matches!(source(&f.expr), Expr::Range(_)) {
            if let syn::Stmt::Expr(Expr::If(i), _) = &f.body.stmts[0] {
                if i.else_branch.is_none() && compares(&text(&i.cond)) && measures(&text(&i.cond)) {
                    self.scan(line, &l.over.clone());
                }
            }
        }
        self.over(l, |s| s.visit_block(&f.body));
    }
    fn visit_expr_while(&mut self, f: &'b syn::ExprWhile) {
        let mut m = Moves::default();
        m.visit_expr_while(f);
        let l = Loop { line: f.while_token.span.start().line, stained: m.0.clone(), moves: m.0, small: false, par: false, free: false, inside: HashSet::new(), axis: false, over: String::new() };
        self.over(l, |s| {
            s.visit_expr(&f.cond);
            s.visit_block(&f.body);
        });
    }
    fn visit_expr_closure(&mut self, c: &'b syn::ExprClosure) {
        visit::visit_expr_closure(self, c);
    }
    fn visit_expr_method_call(&mut self, m: &'b syn::ExprMethodCall) {
        let n = m.method.to_string();
        let line = m.method.span().start().line;
        let e = Expr::MethodCall(m.clone());
        if MATHS.contains(&n.as_str()) {
            self.s.cost += 6;
        }
        // the front of a chain runs as often as its place, the closure once an item
        self.visit_expr(&m.receiver);
        let each = EACH.contains(&n.as_str()) && walks(&m.receiver);
        if SORTS.contains(&n.as_str()) {
            if let Some(Expr::Closure(c)) = m.args.last() {
                self.costly(line, &n, c);
            }
        }
        if (n == "sort" || n.starts_with("sort_")) && m.receiver.to_token_stream().into_iter().count() == 1 {
            self.sorted.push((text(&m.receiver), line));
        }
        if each && !small(&m.receiver) && !matches!(source(&m.receiver), Expr::Range(_)) {
            let t = m.args.iter().map(text).collect::<String>();
            let keeps = matches!(n.as_str(), "min_by" | "max_by" | "any" | "find" | "position" | "min_by_key") || n == "filter" && compares(&t) || n == "fold" && ["min", "max"].iter().any(|x| t.contains(&format!(". {x} (")) || t.contains(&format!(":: {x}")));
            if keeps && (measures(&t) || measures(&text(&m.receiver))) {
                let o = text(source(&m.receiver));
                self.scan(line, &o);
            }
        }
        for a in &m.args {
            match a {
                Expr::Closure(c) if each => {
                    let mut l = self.make(line, &m.receiver, None, &c.body);
                    c.inputs.iter().for_each(|p| pats(p, &mut l.moves));
                    let mut f = Flow::default();
                    f.visit_expr(&c.body);
                    l.stained = f.stained(c.inputs.iter().fold(HashSet::new(), |mut s, p| { pats(p, &mut s); s }));
                    self.over(l, |s| s.visit_expr(&c.body));
                }
                a => {
                    let k = self.s.marks.len();
                    self.visit_expr(a);
                    if n.starts_with("or_insert") || n == "push" || n == "insert" {
                        let mut at = 0;
                        self.s.marks.retain(|m| {
                            at += 1;
                            at <= k || m.kind != "alloc"
                        });
                    }
                }
            }
        }
        if ["to_vec", "to_owned"].contains(&n.as_str()) && self.big() > 0 {
            self.fresh(line, &brief(m), &names(&m.receiver));
        }
        if n == "floor" {
            self.s.floors = true;
        }
        if n.contains("wrapping_mul") {
            self.s.hashes = line;
        }
        self.call(&e, std::iter::once(&*m.receiver).chain(&m.args).collect());
    }
    fn visit_expr_call(&mut self, c: &'b syn::ExprCall) {
        let line = c.span().start().line;
        for a in &c.args {
            if let Expr::Reference(r) = a {
                if let Some(at) = root(&r.expr).and_then(|n| self.closures.get(&n).copied()) {
                    let say = format!("the closure of line {at} makes a new list whenever it is asked, and is handed on to be asked again and again: keep one list for each core");
                    self.mark(line, "alloc", say);
                }
            }
        }
        let n = text(&c.func);
        if n.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x.starts_with("hash") || x.starts_with("rand")) {
            self.s.hashes = line;
        }
        visit::visit_expr_call(self, c);
        self.call(&Expr::Call(c.clone()), c.args.iter().collect());
    }
    fn visit_expr_macro(&mut self, m: &'b syn::ExprMacro) {
        if m.mac.path.is_ident("vec") {
            let parts = m.mac.parse_body_with(|p: syn::parse::ParseStream| {
                let a: Expr = p.parse()?;
                p.parse::<syn::Token![;]>()?;
                Ok((a, p.parse::<Expr>()?))
            });
            if let Ok((a, n)) = parts {
                self.visit_expr(&a);
                if !matches!(n, Expr::Lit(_)) && self.big() > 0 {
                    self.fresh(m.span().start().line, &brief(m), &names(&n));
                }
            }
        } else if let Ok(v) = m.mac.parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated) {
            v.iter().for_each(|e| self.visit_expr(e));
        }
    }
    fn visit_expr_struct(&mut self, s: &'b syn::ExprStruct) {
        let n = self.s.marks.len();
        visit::visit_expr_struct(self, s);
        // a list made for a value that is kept
        let mut k = 0;
        self.s.marks.retain(|m| {
            k += 1;
            k <= n || m.kind != "alloc"
        });
    }
    fn visit_expr_binary(&mut self, b: &'b syn::ExprBinary) {
        self.s.cost += 1;
        visit::visit_expr_binary(self, b);
    }
    fn visit_expr_field(&mut self, f: &'b syn::ExprField) {
        let n = text(&f.member);
        if self.big() > 0 && self.shape(&f.base).and_then(|o| self.field(o, &n)).is_some_and(numbers) && self.row_said.insert(n.clone()) {
            self.mark(f.span().start().line, "layout", format!("every row of `{n}` is a list of its own: one list and a width lie together in memory"));
        }
        visit::visit_expr_field(self, f);
    }
}
impl Walk<'_> {
    /// New memory of the same size in every round
    fn fresh(&mut self, line: usize, what: &str, size: &HashSet<String>) {
        let Some(l) = self.loops.iter().rev().find(|l| !l.small) else { return };
        if size.is_disjoint(&l.moves) {
            let say = format!("`{what}` is made anew in every round of the loop on line {}: make it once and clear what was used", l.line);
            self.mark(line, "alloc", say);
        }
    }
    fn scan(&mut self, line: usize, over: &str) {
        let first = over.split([' ', '.']).next().unwrap_or("").to_string();
        if self.few.contains(&first) || over.starts_with('[') || over.contains(". get (") {
            return;
        }
        let out = self.loops.iter().filter(|l| !l.small).next_back();
        match out {
            Some(l) if !l.moves.contains(&first) => {
                let say = format!("all of `{over}` is looked at in every round of the loop on line {}, and little of it is used: sort it into cells or boxes first", l.line);
                self.mark(line, "scan", say);
            }
            Some(_) => {}
            None => self.s.scans.push((line, over.to_string())),
        }
    }
    /// The comparing of a sort works something out for both sides, every time
    fn costly(&mut self, line: usize, n: &str, c: &syn::ExprClosure) {
        struct Any<'b, 'w>(&'b Walk<'w>, Option<String>);
        impl<'a> Visit<'a> for Any<'_, '_> {
            fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
                if self.0.target(&Expr::Call(c.clone())).is_some() {
                    self.1 = Some(brief(&c.func));
                }
                visit::visit_expr_call(self, c);
            }
            fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
                if MATHS.contains(&c.method.to_string().as_str()) || self.0.target(&Expr::MethodCall(c.clone())).is_some() {
                    self.1 = Some(c.method.to_string());
                }
                visit::visit_expr_method_call(self, c);
            }
        }
        let mut a = Any(self, None);
        a.visit_expr(&c.body);
        // a closure of this function
        let local = names(&c.body).into_iter().find(|n| text(&c.body).contains(&format!("{n} (")) );
        if let Some(f) = a.1.or(local) {
            self.mark(line, "again", format!("`{n}` asks for `{f}` at every comparison: work it out once for each item and compare the numbers"));
        }
    }
}

fn numbers(t: &syn::Type) -> bool {
    let s = text(t).replace(' ', "");
    ["Vec<Vec<u64>>", "Vec<Vec<u32>>", "Vec<Vec<u8>>", "Vec<Vec<bool>>", "Vec<Vec<f32>>", "Vec<Vec<f64>>"].contains(&s.as_str())
}

/// All marks of the workspace, those within the most loops first
pub fn find(w: &World) -> Vec<Mark> {
    let mut by: HashMap<String, Vec<Id>> = HashMap::new();
    for (id, i) in w.items.iter().enumerate() {
        match &i.what {
            What::Method { .. } => by.entry(i.name.clone()).or_default().push(id),
            _ => {}
        }
    }
    let mut all: BTreeMap<Id, Seen> = BTreeMap::new();
    let mut again_text: Vec<Mark> = Vec::new();
    for (id, i) in w.items.iter().enumerate() {
        let (sig, block) = match &i.what {
            What::Fn(f) => (&f.sig, &*f.block),
            What::Method { f, .. } => (&f.sig, &f.block),
            _ => continue,
        };
        if i.made {
            continue;
        }
        let mut k = Walk { w, id, by: &by, loops: Vec::new(), s: Seen::default(), asked: HashMap::new(), sorted: Vec::new(), row_said: HashSet::new(), closures: HashMap::new(), few: HashSet::new() };
        k.s.params = sig.inputs.iter().map(|a| match a {
            syn::FnArg::Receiver(_) => "self".into(),
            syn::FnArg::Typed(t) => text(&t.pat),
        }).collect();
        k.visit_block(block);
        // sorted, and then only a few places of it are read
        let body = text(block);
        for (n, line) in std::mem::take(&mut k.sorted) {
            let uses = body.matches(&format!(" {n} ")).count();
            let few = body.matches(&format!(" {n} [ ")).count() + body.matches(&format!(" {n} . len (")).count() + body.matches(&format!(" {n} . get (")).count();
            let made = body.matches(&format!("mut {n} ")).count() + body.matches(&format!(" {n} . sort")).count() + body.matches(&format!(" {n} . is_empty")).count() + body.matches(&format!(" {n} . push (")).count();
            if few > 0 && uses <= few + made && !body.contains(&format!("{n} [ i ]")) {
                k.mark(line, "sort", format!("`{n}` is sorted, but only a few places of it are read: `select_nth_unstable` finds them without sorting the rest"));
            }
        }
        all.insert(id, k.s);
    }
    // what a call costs, with what it calls
    let mut cost: HashMap<Id, (usize, bool)> = all.iter().map(|(i, s)| (*i, (s.cost, s.loops))).collect();
    for _ in 0..4 {
        let next = all.iter().map(|(i, s)| (*i, (s.cost + s.calls.iter().map(|c| cost.get(&c.to).map_or(0, |c| c.0.min(1000))).sum::<usize>(), s.loops || s.calls.iter().any(|c| cost.get(&c.to).is_some_and(|c| c.1))))).collect();
        cost = next;
    }
    let mut nested: HashMap<Id, usize> = all.iter().map(|(i, s)| (*i, s.most)).collect();
    for _ in 0..4 {
        nested = all.iter().map(|(i, s)| (*i, s.calls.iter().map(|c| c.deep + nested.get(&c.to).copied().unwrap_or(0)).fold(s.most, usize::max).min(9))).collect();
    }
    let heavy = |i: &Id| cost.get(i).is_some_and(|c| c.1 || c.0 >= 14);
    // how deep in loops a function is called, up to three callers away
    let mut hot: HashMap<Id, (usize, bool)> = HashMap::new();
    for _ in 0..3 {
        let old = hot.clone();
        for (i, s) in &all {
            let up = old.get(i).copied().unwrap_or_default();
            for c in &s.calls {
                let e = hot.entry(c.to).or_default();
                *e = (e.0.max(c.deep + up.0).min(9), e.1 || c.par || up.1);
            }
        }
    }
    let warm = |i: &Id| hot.get(i).copied().unwrap_or_default();
    let mut out: Vec<Mark> = Vec::new();
    for (id, s) in &all {
        let up = warm(id);
        for m in &s.marks {
            // the marks of calls carry what is called, until its cost is known
            let mut m = m.clone();
            if m.kind == "again" && m.id != *id {
                if !cost.get(&m.id).is_some_and(|c| c.1 || c.0 >= 25) {
                    continue;
                }
            }
            m.id = *id;
            m.deep += up.0;
            out.push(m);
        }
        for (line, over) in s.scans.iter().filter(|_| up.0 > 0) {
            if over.split([' ', '.']).next().is_some_and(|f| f == "self" || s.params.iter().any(|p| p == f)) {
                out.push(Mark { id: *id, line: *line, kind: "scan", say: format!("all of `{over}` is looked at, and little of it is used, by a function that is called in a loop: sort it into cells or boxes first"), deep: up.0 });
            }
        }
        // a camera that works out its axes for every point
        for c in s.calls.iter().filter(|c| c.deep > 0 && c.same_self) {
            for (_, inner) in all.get(&c.to).into_iter().flat_map(|t| &t.of_self).filter(|x| heavy(&x.1)) {
                let (a, b) = (&w.items[c.to].name, &w.items[*inner].name);
                out.push(Mark { id: *id, line: c.line, kind: "again", say: format!("every `{a}` works out `{b}` anew, which depends only on what does not change in this loop: keep it"), deep: c.deep + up.0 });
            }
        }
        let floors = s.floors || s.calls.iter().any(|c| all.get(&c.to).is_some_and(|t| t.floors && !t.loops));
        if s.hashes > 0 && floors && up.0 > 0 {
            let line = s.hashes;
            out.push(Mark { id: *id, line, kind: "again", say: "random numbers of a cell: neighbouring places ask for the same ones. Keep them in a table and go through the places cell by cell".into(), deep: up.0 });
        }
        if !s.par && up.0 <= 1 && !up.1 && nested[id] >= 3 {
            let long = s.long.iter().copied().chain(s.calls.iter().filter(|c| c.deep == 1 && !c.par).filter_map(|c| Some((c.outer?, c))).filter(|(_, c)| nested.get(&c.to).is_some_and(|n| *n >= 2)).filter(|c| s.free.contains(&c.0)).map(|c| (c.0, true)));
            if let Some((line, _)) = long.min() {
                out.push(Mark { id: *id, line, kind: "core", say: "a loop with loops inside runs on one core: if the rounds do not need each other, give them to all cores".into(), deep: 1 });
            }
        }
    }
    // the same costly question with the same words, along different ways
    let mut asks: HashMap<Id, BTreeMap<(Id, Vec<String>), BTreeSet<usize>>> = HashMap::new();
    for _ in 0..3 {
        let mut next: HashMap<Id, BTreeMap<(Id, Vec<String>), BTreeSet<usize>>> = HashMap::new();
        for (id, s) in &all {
            let mine = next.entry(*id).or_default();
            for (k, c) in s.calls.iter().enumerate().filter(|c| c.1.deep == 0) {
                if cost.get(&c.to).is_some_and(|c| c.1) {
                    mine.entry((c.to, c.args.clone())).or_default().insert(k);
                }
                let Some(t) = all.get(&c.to) else { continue };
                for (g, args) in asks.get(&c.to).into_iter().flat_map(|m| m.keys()) {
                    // in the words of the caller
                    let there: Option<Vec<String>> = args.iter().map(|a| {
                        let (first, rest) = a.split_once(' ').map_or((a.as_str(), ""), |x| x);
                        t.params.iter().position(|p| p == first).and_then(|p| c.args.get(p)).map(|x| if rest.is_empty() { x.clone() } else { format!("{x} {rest}") })
                    }).collect();
                    if let Some(a) = there {
                        mine.entry((*g, a)).or_default().insert(k);
                    }
                }
            }
        }
        asks = next;
    }
    for (id, m) in &asks {
        let moved = {
            let mut v = Moves::default();
            match &w.items[*id].what {
                What::Fn(f) => v.visit_block(&f.block),
                What::Method { f, .. } => v.visit_block(&f.block),
                _ => {}
            }
            v.0
        };
        for ((g, args), at) in m.iter().filter(|x| x.1.len() > 1) {
            let does = match &w.items[*g].what {
                What::Fn(f) => acts(&f.sig),
                What::Method { f, .. } => acts(&f.sig),
                _ => false,
            };
            if does || warm(id).0 == 0 || args.is_empty() || args.iter().any(|a| a.contains('|')) || args.iter().any(|a| moved.contains(a.split(' ').next().unwrap_or("")) && !a.starts_with("self")) {
                continue;
            }
            let s = &all[id];
            let line = s.calls[*at.iter().next().unwrap()].line;
            again_text.push(Mark { id: *id, line, kind: "again", say: format!("`{}({})` is worked out {} times for the same arguments, here or in what is called here: work it out once and hand it on", w.items[*g].name, args.join(", ").replace(" . ", "."), at.len()), deep: warm(id).0 });
        }
    }
    out.extend(again_text);
    out.sort_by(|a, b| b.deep.cmp(&a.deep).then(a.cmp(b)));
    let mut seen = HashSet::new();
    out.retain(|m| seen.insert((m.id, m.line, m.kind)));
    out
}

/// How many of the known causes in `known` are found: lines for reading, and `(found, of)`
pub fn judge(w: &World, root: &std::path::Path, marks: &[Mark], known: &str, case: &str) -> (String, usize, usize) {
    let (mut o, mut hit, mut of) = (String::new(), 0, 0);
    for l in known.lines().filter(|l| !l.starts_with('#')) {
        let v: Vec<&str> = l.split('\t').collect();
        if v.len() < 5 || v[0] != case {
            continue;
        }
        of += 1;
        let m = marks.iter().find(|m| {
            let i = &w.items[m.id];
            w.files[i.file].path.strip_prefix(root).is_ok_and(|p| p == std::path::Path::new(v[1])) && (v[2] == "*" || v[2].split(',').any(|n| n == i.name)) && v[3].split(',').any(|k| k == m.kind)
        });
        hit += usize::from(m.is_some());
        o += &format!("{}\t{}\t{}\n", m.map_or("missed".into(), |m| format!("found at line {}: {}", m.line, m.say)), v[2], v[4]);
    }
    (o, hit, of)
}
