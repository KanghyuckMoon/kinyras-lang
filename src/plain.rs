//! Makes exported Rust read like Rust that somebody wrote: `kin rust file.kin -- plain`.
//!
//! `rust_out` writes safe but noisy text. Here it is parsed and printed again without needless brackets, `mut`, labels, number
//! endings and name numbers, and without helpers that nothing uses. The arithmetic and its order stay as they are.
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::visit_mut::{self, VisitMut};
use syn::{Block, Expr, Item, Lit, Pat, Stmt, Token};

/// Stands between the helpers and the program
pub const SPLIT: &str = "\nconst KIN_SPLIT: () = ();\n";
/// `kin_note!("text")` becomes a comment
pub const NOTE: &str = "kin_note!(";

/// Puts the functions `Shape__method` into `impl Shape`, after the shape
fn methods(items: Vec<Item>, homes: &HashMap<String, (String, String)>) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let mut of: Vec<(String, Vec<syn::ImplItem>)> = Vec::new();
    for mut i in items {
        let id = match &mut i { Item::Fn(f) => &mut f.sig.ident, Item::Const(c) => &mut c.ident, _ => { out.push(i); continue } };
        let full = id.to_string();
        let tail = ["__kept", "__few"].into_iter().find(|t| full.ends_with(t)).unwrap_or("");
        let Some((shape, m)) = homes.get(&full[..full.len() - tail.len()]) else { out.push(i); continue };
        *id = syn::Ident::new(&format!("{m}{tail}"), id.span());
        let item = match i {
            Item::Fn(mut f) => {
                for a in &mut f.sig.inputs {
                    let syn::FnArg::Receiver(r) = a else { continue };
                    let syn::Type::Reference(t) = &*r.ty else { continue };
                    if t.lifetime.is_none() { *a = if t.mutability.is_some() { syn::parse_quote!(&mut self) } else { syn::parse_quote!(&self) }; }
                }
                syn::ImplItem::Fn(syn::ImplItemFn { attrs: f.attrs, vis: f.vis, defaultness: None, sig: f.sig, block: *f.block })
            }
            Item::Const(c) => syn::ImplItem::Const(syn::parse2(c.to_token_stream()).expect("a constant is one everywhere")),
            _ => unreachable!(),
        };
        // a function of its own keeps its place, so that an `impl` stands where its first method was
        match of.iter_mut().find(|x| x.0 == *shape) {
            Some(x) => x.1.push(item),
            None => {
                of.push((shape.clone(), vec![item]));
                let s = syn::Ident::new(shape, proc_macro2::Span::call_site());
                out.push(syn::parse_quote!(impl #s {}));
            }
        }
    }
    for i in &mut out {
        if let Item::Impl(x) = i {
            let n = x.self_ty.to_token_stream().to_string();
            if let Some(k) = of.iter().position(|o| o.0 == n) { x.items = of.swap_remove(k).1; }
        }
    }
    out
}

/// `homes`: the functions that are methods, with their shape and name
pub fn tidy(text: &str, homes: &HashMap<String, (String, String)>) -> String {
    let mut file = syn::parse_file(text).unwrap_or_else(|e| panic!("the exported Rust cannot be read: {e}\n{text}"));
    let at = file.items.iter().position(|i| matches!(i, Item::Const(c) if c.ident == "KIN_SPLIT")).expect("the export marks where the program starts");
    let mut notes = Vec::new();
    let taken: HashSet<String> = file.items.iter().filter_map(name).collect();
    for i in &mut file.items {
        Open { notes: &mut notes }.visit_item_mut(i);
        Shorter { around: Vec::new(), needed: HashSet::new() }.visit_item_mut(i);
        if let Item::Fn(f) = i {
            let mut m = Changed::default();
            m.visit_item_fn(f);
            let mut uses = HashMap::new();
            count(f.block.to_token_stream(), &mut uses);
            let mut l = Lines { changed: &m.0, same: Vec::new(), uses };
            l.visit_block_mut(&mut f.block);
            for (new, old) in std::mem::take(&mut l.same).into_iter().rev() {
                Rename { names: [(new, old)].into(), changed: HashSet::new() }.visit_block_mut(&mut f.block);
            }
            let mut m = Changed::default();
            m.visit_item_fn(f);
            let mut uses = HashMap::new();
            count(f.to_token_stream(), &mut uses);
            let mut n = Bound { uses, seen: Vec::new(), taken: &taken, names: HashMap::new() };
            n.visit_item_fn(f);
            Rename { names: n.names, changed: m.0 }.visit_item_fn_mut(f);
        }
        Brackets.visit_item_mut(i);
    }
    let program = file.items.split_off(at + 1);
    file.items.pop();
    // what is written for the shapes of the program goes with the helpers
    let (program, more): (Vec<Item>, Vec<Item>) = program.into_iter().partition(|i| match i {
        Item::Fn(f) => !f.sig.ident.to_string().starts_with("kin_"),
        // the traits of the host stay with the shapes
        Item::Impl(x) => x.trait_.as_ref().is_some_and(|t| t.1.segments.len() > 1 && !["std", "core", "serde"].iter().any(|n| t.1.segments[0].ident == n)),
        i => !matches!(i, Item::Macro(_)),
    });
    file.items.extend(more);
    let program = methods(program, homes);
    let (uses, helpers): (Vec<Item>, Vec<Item>) = file.items.into_iter().partition(|i| matches!(i, Item::Use(_)));
    // helpers that the program needs, and those that these need
    let mut words = HashSet::new();
    program.iter().for_each(|i| idents(i.to_token_stream(), &mut words));
    let mut keep = vec![false; helpers.len()];
    loop {
        let mut more = false;
        for (k, i) in helpers.iter().enumerate() {
            if !keep[k] && name(i).is_none_or(|n| words.contains(&n)) {
                idents(i.to_token_stream(), &mut words);
                keep[k] = true;
                more = true;
            }
        }
        if !more { break; }
    }
    let helpers: Vec<Item> = helpers.into_iter().zip(keep).filter(|x| x.1).map(|x| x.0).collect();
    let uses: Vec<Item> = uses.into_iter().filter(|i| { let mut w = HashSet::new(); idents(i.to_token_stream(), &mut w); w.contains("outside") || w.iter().any(|w| w.starts_with(char::is_uppercase) && words.contains(w)) }).collect();
    let mut s = String::from("// Written by Kinyras from its own source, to be kept and edited as ordinary Rust.\n#![allow(dead_code, non_snake_case)]\n");
    s += &print(uses, "", &notes);
    s += &print(program, "\n", &notes);
    if !helpers.is_empty() {
        s += "\n// What the code above uses from the Kinyras library\n";
        s += &print(helpers, "\n", &notes);
    }
    s
}

fn print(items: Vec<Item>, between: &str, notes: &[String]) -> String {
    let mut out = String::new();
    for i in items {
        out += between;
        out += &prettyplease::unparse(&syn::File { shebang: None, attrs: Vec::new(), items: vec![i] });
    }
    let mut s = String::new();
    for l in out.lines() {
        let gap = l.len() - l.trim_start().len();
        match l.trim_start().strip_prefix("kin_note_").and_then(|x| x.strip_suffix("();")).and_then(|x| x.parse::<usize>().ok()) {
            Some(k) => { let _ = writeln!(s, "{}// {}", &l[..gap], notes[k]); }
            None => { let _ = writeln!(s, "{l}"); }
        }
    }
    close(&s)
}
fn name(i: &Item) -> Option<String> {
    Some(match i {
        Item::Fn(f) => f.sig.ident.to_string(),
        Item::Type(t) => t.ident.to_string(),
        Item::Trait(t) => t.ident.to_string(),
        Item::Const(t) => t.ident.to_string(),
        Item::Static(t) => t.ident.to_string(),
        Item::Struct(t) => t.ident.to_string(),
        Item::Enum(t) => t.ident.to_string(),
        Item::Mod(t) => t.ident.to_string(),
        Item::Macro(m) => m.ident.as_ref()?.to_string(),
        _ => return None,
    })
}
fn idents(t: TokenStream, out: &mut HashSet<String>) {
    for t in t {
        match t {
            TokenTree::Ident(i) => { out.insert(i.to_string()); }
            TokenTree::Group(g) => idents(g.stream(), out),
            _ => {}
        }
    }
}

type Args = Punctuated<Expr, Token![,]>;
fn plain_call(name: &str, args: Args) -> Expr {
    let f = syn::Ident::new(name, proc_macro2::Span::call_site());
    syn::parse_quote!(#f(#args))
}
/// `vec!`, `assert!` and the notes hold bare tokens. As calls of `kin_vec`, `kin_fill`, `kin_assert` and `kin_note_3` they are seen by
/// everything below. `print` turns them back
struct Open<'a> {
    notes: &'a mut Vec<String>,
}
impl VisitMut for Open<'_> {
    fn visit_block_mut(&mut self, b: &mut Block) {
        // a name alone, where what an arm gave is not wanted
        b.stmts.retain(|s| !matches!(s, Stmt::Expr(Expr::Path(_), Some(_))));
        visit_mut::visit_block_mut(self, b);
    }
    fn visit_expr_mut(&mut self, e: &mut Expr) {
        if let Expr::Macro(m) = e {
            if let Some(x) = self.open(&m.mac) { *e = x; }
        }
        visit_mut::visit_expr_mut(self, e);
    }
    fn visit_stmt_mut(&mut self, s: &mut Stmt) {
        if let Stmt::Macro(m) = s {
            if let Some(x) = self.open(&m.mac) { *s = Stmt::Expr(x, Some(Default::default())); }
        }
        visit_mut::visit_stmt_mut(self, s);
    }
}
impl Open<'_> {
    fn open(&mut self, m: &syn::Macro) -> Option<Expr> {
        if m.path.is_ident("kin_note") {
            self.notes.push(m.parse_body::<syn::LitStr>().ok()?.value());
            return Some(plain_call(&format!("kin_note_{}", self.notes.len() - 1), Args::new()));
        }
        if m.path.is_ident("assert") {
            let mut v = m.parse_body_with(Args::parse_terminated).ok()?;
            if v.len() == 2 && matches!(&v[1], Expr::Lit(l) if matches!(&l.lit, Lit::Str(s) if s.value().is_empty())) { v.pop(); }
            if let Some(Expr::Lit(l)) = v.get_mut(1) {
                if let Lit::Str(s) = &l.lit { l.lit = Lit::Str(syn::LitStr::new(s.value().trim_start(), s.span())); }
            }
            return Some(plain_call("kin_assert", v));
        }
        if let Some(n) = CALLS.iter().find(|n| m.path.is_ident(n)) {
            return Some(plain_call(&format!("kin_{n}"), m.parse_body_with(Args::parse_terminated).ok()?));
        }
        if !m.path.is_ident("vec") { return None; }
        if let Ok(v) = m.parse_body_with(Args::parse_terminated) { return Some(plain_call("kin_vec", v)); }
        let (a, n) = m.parse_body_with(|p: syn::parse::ParseStream| { let a: Expr = p.parse()?; p.parse::<Token![;]>()?; Ok((a, p.parse::<Expr>()?)) }).ok()?;
        Some(plain_call("kin_fill", [a, n].into_iter().collect()))
    }
}
/// Macros whose arguments are plain values
const CALLS: [&str; 3] = ["format", "panic", "assert_eq"];
/// Writes the calls that `Open` made as macros again
fn close(text: &str) -> String {
    let mut s = text.replace("kin_assert(", "assert!(");
    for n in CALLS { s = s.replace(&format!("kin_{n}("), &format!("{n}!(")); }
    for (call, fill) in [("kin_vec(", false), ("kin_fill(", true)] {
        while let Some(at) = s.find(call) {
            let (mut deep, mut comma, mut end) = (0, 0, 0);
            let b = s.as_bytes();
            let mut i = at + call.len() - 1;
            while i < b.len() {
                match b[i] {
                    b'(' | b'[' | b'{' => deep += 1,
                    b')' | b']' | b'}' => { deep -= 1; if deep == 0 { end = i; break; } }
                    b',' if deep == 1 && comma == 0 => comma = i,
                    b'"' => { i += 1; while b[i] != b'"' { i += if b[i] == b'\\' { 2 } else { 1 }; } }
                    b'/' if b[i + 1] == b'/' => while b[i] != b'\n' { i += 1; },
                    _ => {}
                }
                i += 1;
            }
            s.replace_range(end..=end, "]");
            if fill { s.replace_range(comma..=comma, ";"); }
            s.replace_range(at..at + call.len(), "vec![");
        }
    }
    s
}
fn called<'a>(e: &'a Expr, name: &str) -> Option<&'a Args> {
    match e {
        Expr::Call(c) if matches!(&*c.func, Expr::Path(p) if p.path.is_ident(name)) => Some(&c.args),
        _ => None,
    }
}

enum Around {
    Loop(String),
    /// A labelled block: inside it, a loop can only be left by name
    Block,
}
/// Brackets, blocks around a single value, labels and the endings of numbers
struct Shorter {
    around: Vec<Around>,
    needed: HashSet<String>,
}
impl Shorter {
    fn label(&mut self, l: &mut Option<syn::Lifetime>) {
        let Some(n) = l.as_ref().map(|l| l.ident.to_string()) else { return };
        if !n.starts_with('w') { return; }
        if matches!(self.around.last(), Some(Around::Loop(x)) if *x == n) { *l = None } else { self.needed.insert(n); }
    }
    fn looped(&mut self, l: &mut Option<syn::Label>, go: impl FnOnce(&mut Self)) {
        let n = l.as_ref().map_or(String::new(), |l| l.name.ident.to_string());
        self.around.push(Around::Loop(n.clone()));
        go(self);
        self.around.pop();
        if !self.needed.contains(&n) { *l = None; }
    }
}
impl VisitMut for Shorter {
    fn visit_expr_for_loop_mut(&mut self, e: &mut syn::ExprForLoop) {
        let mut l = e.label.take();
        self.looped(&mut l, |s| visit_mut::visit_expr_for_loop_mut(s, e));
        e.label = l;
    }
    fn visit_expr_while_mut(&mut self, e: &mut syn::ExprWhile) {
        let mut l = e.label.take();
        self.looped(&mut l, |s| visit_mut::visit_expr_while_mut(s, e));
        e.label = l;
    }
    fn visit_expr_loop_mut(&mut self, e: &mut syn::ExprLoop) {
        let mut l = e.label.take();
        self.looped(&mut l, |s| visit_mut::visit_expr_loop_mut(s, e));
        e.label = l;
    }
    fn visit_expr_break_mut(&mut self, e: &mut syn::ExprBreak) {
        self.label(&mut e.label);
        visit_mut::visit_expr_break_mut(self, e);
    }
    fn visit_expr_continue_mut(&mut self, e: &mut syn::ExprContinue) {
        self.label(&mut e.label);
    }
    fn visit_expr_block_mut(&mut self, e: &mut syn::ExprBlock) {
        let named = e.label.is_some();
        if named { self.around.push(Around::Block); }
        visit_mut::visit_expr_block_mut(self, e);
        if named { self.around.pop(); }
    }
    fn visit_expr_mut(&mut self, e: &mut Expr) {
        loop {
            match e {
                Expr::Paren(p) => *e = std::mem::replace(&mut p.expr, Expr::PLACEHOLDER),
                Expr::Block(b) if b.label.is_none() && b.attrs.is_empty() && matches!(&b.block.stmts[..], [Stmt::Expr(_, None)]) => {
                    let Some(Stmt::Expr(x, None)) = b.block.stmts.pop() else { unreachable!() };
                    *e = x;
                }
                _ => break,
            }
        }
        visit_mut::visit_expr_mut(self, e);
        if let Expr::Call(c) = e {
            let to = c.func.to_token_stream().to_string().replace(' ', "");
            let to = match to.as_str() {
                "KinCast::real" => "f32",
                "KinCast::wide" => "f64",
                "KinCast::int" | "kin_truth" => "i64",
                "kin_index" => "usize",
                t => t.strip_prefix("KinNarrow::").unwrap_or(""),
            };
            if !to.is_empty() {
                let (x, t) = (c.args.pop().unwrap().into_value(), syn::Ident::new(to, proc_macro2::Span::call_site()));
                *e = if number(&x) && to == "usize" { let mut x = x; bare(&mut x); x } else { cast(x, t) };
            }
        }
        // `Vec::with_capacity(5.max(0))`
        if let Expr::MethodCall(m) = e {
            if m.method == "max" && matches!(&*m.receiver, Expr::Lit(l) if matches!(l.lit, Lit::Int(_))) && m.args[0].to_token_stream().to_string() == "0" {
                *e = std::mem::replace(&mut m.receiver, Expr::PLACEHOLDER);
            }
        }
        match e {
            Expr::Binary(b) if !number(&b.left) => bare(&mut b.right),
            Expr::Binary(b) if !number(&b.right) => bare(&mut b.left),
            Expr::Range(r) => if let (Some(a), Some(b)) = (&mut r.start, &mut r.end) {
                if number(b) { bare(b) } else { bare(a) }
            },
            Expr::Assign(a) => bare(&mut a.right),
            // through a reference, Rust finds the place by itself
            Expr::Index(i) => direct(&mut i.expr),
            Expr::Field(f) => direct(&mut f.base),
            Expr::MethodCall(m) => {
                m.args.iter_mut().for_each(bare);
                if ["to_vec", "clone", "len", "push", "extend", "truncate", "reverse", "is_some"].contains(&m.method.to_string().as_str()) { direct(&mut m.receiver) }
            }
            Expr::Call(c) => if let Expr::Path(p) = &*c.func {
                // the parameters of a function have types
                if p.path.segments.last().is_some_and(|s| s.ident.to_string().starts_with(char::is_lowercase) && !s.ident.to_string().starts_with("kin_")) {
                    c.args.iter_mut().for_each(bare);
                    for a in &mut c.args {
                        if let Expr::Reference(r) = a {
                            if let (None, Expr::Unary(u)) = (r.mutability, &mut *r.expr) {
                                if matches!((&u.op, &*u.expr), (syn::UnOp::Deref(_), Expr::Path(_) | Expr::Call(_))) { *a = std::mem::replace(&mut u.expr, Expr::PLACEHOLDER); }
                            }
                        }
                    }
                }
            },
            Expr::Struct(s) => s.fields.iter_mut().for_each(|f| bare(&mut f.expr)),
            Expr::Return(r) => if let Some(e) = &mut r.expr { bare(e) },
            Expr::If(i) => if let Some((_, b)) = &mut i.else_branch {
                if let Expr::Block(x) = &mut **b {
                    if let [Stmt::Expr(Expr::If(_), None)] = &x.block.stmts[..] {
                        let Some(Stmt::Expr(y, _)) = x.block.stmts.pop() else { unreachable!() };
                        **b = y;
                    }
                }
            },
            _ => {}
        }
    }
    fn visit_local_mut(&mut self, l: &mut syn::Local) {
        visit_mut::visit_local_mut(self, l);
        if let (Pat::Type(_), Some(i)) = (&l.pat, &mut l.init) { bare(&mut i.expr); }
    }
    fn visit_item_fn_mut(&mut self, f: &mut syn::ItemFn) {
        visit_mut::visit_item_fn_mut(self, f);
        tail(&mut f.block);
    }
    fn visit_item_const_mut(&mut self, c: &mut syn::ItemConst) {
        visit_mut::visit_item_const_mut(self, c);
        bare(&mut c.expr);
    }
    fn visit_item_static_mut(&mut self, c: &mut syn::ItemStatic) {
        visit_mut::visit_item_static_mut(self, c);
        bare(&mut c.expr);
    }
}
fn cast(x: Expr, t: syn::Ident) -> Expr {
    let x = match x {
        // the length of a list fits everywhere
        Expr::Cast(c) if t != "i64" && matches!(&*c.expr, Expr::MethodCall(m) if m.method == "len") => c.expr,
        x => Box::new(x),
    };
    Expr::Cast(syn::ExprCast { attrs: Vec::new(), expr: x, as_token: Default::default(), ty: Box::new(syn::parse_quote!(#t)) })
}
/// `*x` -> `x`
fn direct(e: &mut Expr) {
    if let Expr::Unary(u) = e {
        if matches!(u.op, syn::UnOp::Deref(_)) { *e = std::mem::replace(&mut u.expr, Expr::PLACEHOLDER); }
    }
}
/// Made of written numbers only, so nothing else says its type
fn number(e: &Expr) -> bool {
    match e {
        Expr::Lit(_) => true,
        Expr::Unary(u) => number(&u.expr),
        Expr::Binary(b) => number(&b.left) && number(&b.right),
        _ => false,
    }
}
fn tail(b: &mut Block) {
    if let Some(Stmt::Expr(e, None)) = b.stmts.last_mut() { bare(e) }
}
/// Takes `f32` off `1.0f32` where the place it stands in says the type
fn bare(e: &mut Expr) {
    match e {
        Expr::Lit(l) => match &l.lit {
            Lit::Float(f) => l.lit = Lit::Float(syn::LitFloat::new(f.base10_digits(), f.span())),
            Lit::Int(i) => l.lit = Lit::Int(syn::LitInt::new(i.base10_digits(), i.span())),
            _ => {}
        },
        Expr::Unary(u) => bare(&mut u.expr),
        Expr::Binary(b) if matches!(b.op, syn::BinOp::Add(_) | syn::BinOp::Sub(_) | syn::BinOp::Mul(_) | syn::BinOp::Div(_) | syn::BinOp::Rem(_)) => {
            bare(&mut b.left);
            bare(&mut b.right);
        }
        Expr::Array(a) => a.elems.iter_mut().for_each(bare),
        Expr::Repeat(a) => bare(&mut a.expr),
        Expr::Tuple(a) => a.elems.iter_mut().for_each(bare),
        Expr::Call(_) if called(e, "kin_vec").is_some() || called(e, "kin_fill").is_some() => if let Expr::Call(c) = e { c.args.iter_mut().for_each(bare) },
        Expr::Block(b) if b.label.is_none() => tail(&mut b.block),
        Expr::If(i) => {
            tail(&mut i.then_branch);
            if let Some((_, b)) = &mut i.else_branch { bare(b) }
        }
        _ => {}
    }
}

fn count(t: TokenStream, out: &mut HashMap<String, usize>) {
    for t in t {
        match t {
            TokenTree::Ident(i) => *out.entry(i.to_string()).or_default() += 1,
            TokenTree::Group(g) => count(g.stream(), out),
            _ => {}
        }
    }
}
fn ident(e: &Expr) -> Option<String> {
    if let Expr::Path(p) = e { p.path.get_ident().map(|i| i.to_string()) } else { None }
}
/// Statements that were written the long way round. Every name of a function still has its own number here, so lines can leave a block
/// without meeting another name
struct Lines<'a> {
    changed: &'a HashSet<String>,
    /// names that are only another name
    same: Vec<(String, String)>,
    uses: HashMap<String, usize>,
}
impl Lines<'_> {
    fn used(&self, n: &str) -> usize {
        self.uses.get(n).copied().unwrap_or(0)
    }
    /// `let t: (A, B) = e; let a: A = t.0; let b: B = t.1;` -> `let (a, b): (A, B) = e;`
    fn parts(&self, v: &mut Vec<Stmt>) {
        for k in 0..v.len() {
            let Some(Stmt::Local(l)) = v.get(k) else { continue };
            let Pat::Type(t) = &l.pat else { continue };
            let (Pat::Ident(p), syn::Type::Tuple(ty)) = (&*t.pat, &*t.ty) else { continue };
            let (n, whole) = (ty.elems.len(), p.ident.to_string());
            let mut names = Punctuated::<Pat, Token![,]>::new();
            for (i, s) in v[k + 1..].iter().take(n).enumerate() {
                let Stmt::Local(l) = s else { break };
                let (Pat::Type(t), Some(e)) = (&l.pat, &l.init) else { break };
                let Expr::Field(f) = &*e.expr else { break };
                if ident(&f.base).as_ref() != Some(&whole) || !matches!(&f.member, syn::Member::Unnamed(m) if m.index as usize == i) { break; }
                names.push((*t.pat).clone());
            }
            if n < 2 || names.len() != n || self.used(&whole) != n + 1 { continue; }
            let Some(Stmt::Local(l)) = v.get_mut(k) else { unreachable!() };
            let Pat::Type(t) = &mut l.pat else { unreachable!() };
            t.pat = Box::new(syn::parse::Parser::parse2(Pat::parse_single, quote::quote!((#names))).unwrap());
            v.drain(k + 1..=k + n);
        }
    }
    /// `let a = x; let b = y; S { a: a, b: b }` -> `S { a: x, b: y }`
    fn fields(&self, v: &mut Vec<Stmt>) {
        let Some(k) = v.len().checked_sub(1) else { return };
        let (before, last) = v.split_at_mut(k);
        let e = match &mut last[0] {
            Stmt::Expr(Expr::Return(r), _) => match &mut r.expr { Some(e) => &mut **e, None => return },
            Stmt::Expr(Expr::MethodCall(m), _) if m.method == "push" => &mut m.args[0],
            Stmt::Expr(e, None) => e,
            _ => return,
        };
        let Expr::Struct(x) = e else { return };
        let mut at = k;
        for f in x.fields.iter_mut().rev() {
            let Some(n) = ident(&f.expr) else { continue };
            let Some(Stmt::Local(l)) = at.checked_sub(1).map(|i| &mut before[i]) else { break };
            let Pat::Ident(p) = (match &l.pat { Pat::Type(t) => &*t.pat, p => p }) else { break };
            let Some(i) = &mut l.init else { break };
            if p.ident != n { continue; }
            let mut words = HashSet::new();
            idents(i.expr.to_token_stream(), &mut words);
            // long ones read better on a line of their own
            if self.used(&n) != 2 || words.contains("mut") || words.contains("return") || i.expr.to_token_stream().to_string().len() > 90 { break; }
            f.expr = std::mem::replace(&mut i.expr, Expr::PLACEHOLDER);
            at -= 1;
        }
        v.drain(at..k);
    }
    /// Lines that are there only for the way they were written: a loop that runs once, a list made to be looped over, an empty list
    /// that is replaced at once
    fn once(&self, v: &mut Vec<Stmt>) {
        let mut out: Vec<Stmt> = Vec::new();
        for mut s in std::mem::take(v) {
            if let Stmt::Expr(Expr::ForLoop(f), _) = &mut s {
                if f.label.is_none() && matches!(&*f.pat, Pat::Wild(_)) && f.expr.to_token_stream().to_string() == "0 .. 1" && !leaves(&f.body) {
                    out.append(&mut f.body.stmts);
                    continue;
                }
                // `let t: Vec<T> = vec![a, b]; for &x in t.iter()` -> `for x in [a, b]`
                if let Some(items) = out.last().and_then(|l| self.listed(l, f)) {
                    let Pat::Reference(p) = &*f.pat else { unreachable!() };
                    let p = p.pat.clone();
                    *f.expr = syn::parse_quote!([#items]);
                    f.pat = p;
                    out.pop();
                }
            }
            // `let mut a = vec![]; a = together(..); let b = a;` -> `let b = together(..);`
            if let [.., Stmt::Local(l), Stmt::Expr(Expr::Assign(a), _)] = &mut out[..] {
                let whole = ident(&a.left).filter(|n| called(&a.right, "together").is_some() && matches!(&l.pat, Pat::Type(t) if matches!(&*t.pat, Pat::Ident(p) if p.ident == n)));
                let to = match &mut s {
                    Stmt::Expr(e, None) => Some(e),
                    Stmt::Local(l) => l.init.as_mut().map(|i| &mut *i.expr),
                    _ => None,
                };
                if let Some(e) = to.filter(|e| whole.is_some() && ident(e) == whole) {
                    *e = std::mem::replace(&mut a.right, Expr::PLACEHOLDER);
                    out.truncate(out.len() - 2);
                }
            }
            out.push(s);
        }
        *v = out;
    }
    /// The items of a list that only this loop reads. One of them must say its type by itself
    fn listed(&self, l: &Stmt, f: &syn::ExprForLoop) -> Option<Args> {
        let (Stmt::Local(l), Expr::MethodCall(m), Pat::Reference(_)) = (l, &*f.expr, &*f.pat) else { return None };
        let n = ident(&m.receiver).filter(|_| m.method == "iter")?;
        // where it is made, its length and its item
        if self.used(&n) != 3 || !matches!(&l.pat, Pat::Type(t) if matches!(&*t.pat, Pat::Ident(p) if p.ident == n)) { return None; }
        let items = called(&l.init.as_ref()?.expr, "kin_vec")?;
        items.iter().any(|e| ident(e).is_some()).then(|| items.clone())
    }
    /// `if x.is_some() { let a: T = *x.as_ref().unwrap(); .. }` -> `if let Some(a) = x { .. }`, and
    /// `if x.is_some() { *x.as_ref().unwrap() } else { 0.0 }` -> `x.unwrap_or(0.0)`. What `*` can take out is copied, and so is `x`
    fn some(&self, e: &mut Expr) {
        let Expr::If(i) = e else { return };
        let Expr::MethodCall(m) = &*i.cond else { return };
        let Some(x) = ident(&m.receiver).filter(|x| m.method == "is_some" && !self.changed.contains(x)) else { return };
        let inside = format!("* {x} . as_ref () . unwrap ()");
        let is = |e: &Expr| e.to_token_stream().to_string() == inside;
        let x = m.receiver.clone();
        if let ([Stmt::Expr(a, None)], Some((_, b))) = (&i.then_branch.stmts[..], &i.else_branch) {
            let b = match &**b { Expr::Block(b) => match &b.block.stmts[..] { [Stmt::Expr(b, None)] => b, _ => return }, b => b };
            if is(a) && matches!(b, Expr::Lit(_) | Expr::Path(_)) {
                *e = syn::parse_quote!(#x.unwrap_or(#b));
            }
            return;
        }
        let Some(Stmt::Local(l)) = i.then_branch.stmts.first() else { return };
        let (Pat::Type(t), Some(v)) = (&l.pat, &l.init) else { return };
        if !is(&v.expr) { return; }
        let p = &t.pat;
        *i.cond = Expr::Let(syn::ExprLet { attrs: Vec::new(), let_token: Default::default(), pat: Box::new(syn::parse::Parser::parse2(Pat::parse_single, quote::quote!(Some(#p))).unwrap()), eq_token: Default::default(), expr: x });
        i.then_branch.stmts.remove(0);
    }
    /// `for i in 0..xs.len() as i64 { let x: T = xs[i as usize]; .. }` -> `for &x in xs.iter() { .. }`
    fn each(&self, f: &mut syn::ExprForLoop) {
        let (Pat::Ident(i), Expr::Range(r)) = (&*f.pat, &*f.expr) else { return };
        let Some(Expr::Cast(c)) = r.end.as_deref() else { return };
        let (Some(a), Expr::MethodCall(m)) = (&r.start, &*c.expr) else { return };
        let Some(xs) = ident(&m.receiver) else { return };
        if a.to_token_stream().to_string() != "0" || m.method != "len" || self.changed.contains(&xs) || self.used(&i.ident.to_string()) != 2 { return; }
        let Some(Stmt::Local(l)) = f.body.stmts.first() else { return };
        let Some(e) = &l.init else { return };
        let (by, at) = match &*e.expr { Expr::Reference(r) if r.mutability.is_none() => (true, &*r.expr), e => (false, e) };
        let Expr::Index(x) = at else { return };
        if ident(&x.expr).as_ref() != Some(&xs) || x.index.to_token_stream().to_string() != format!("{} as usize", i.ident) { return; }
        let Pat::Ident(p) = (match &l.pat { Pat::Type(t) => &*t.pat, p => p }) else { return };
        let mut p = p.clone();
        if self.changed.contains(&p.ident.to_string()) { return; }
        p.mutability = None;
        *f.pat = if by { Pat::Ident(p) } else { syn::parse::Parser::parse2(Pat::parse_single, quote::quote!(&#p)).unwrap() };
        let from = m.receiver.clone();
        *f.expr = syn::parse_quote!(#from.iter());
        f.body.stmts.remove(0);
    }
}
/// Whether a line inside jumps out of the loop with this body. In a loop further inside, only a jump with a label can
fn leaves(b: &Block) -> bool {
    struct Jumps { found: bool, deep: usize }
    impl Jumps {
        fn jump(&mut self, label: bool) { self.found |= label || self.deep == 0; }
        fn inside(&mut self, go: impl FnOnce(&mut Self)) {
            self.deep += 1;
            go(self);
            self.deep -= 1;
        }
    }
    impl Visit<'_> for Jumps {
        fn visit_expr_break(&mut self, x: &syn::ExprBreak) {
            self.jump(x.label.is_some());
            syn::visit::visit_expr_break(self, x);
        }
        fn visit_expr_continue(&mut self, x: &syn::ExprContinue) { self.jump(x.label.is_some()); }
        fn visit_expr_for_loop(&mut self, x: &syn::ExprForLoop) { self.inside(|s| syn::visit::visit_expr_for_loop(s, x)); }
        fn visit_expr_while(&mut self, x: &syn::ExprWhile) { self.inside(|s| syn::visit::visit_expr_while(s, x)); }
        fn visit_expr_loop(&mut self, x: &syn::ExprLoop) { self.inside(|s| syn::visit::visit_expr_loop(s, x)); }
    }
    let mut j = Jumps { found: false, deep: 0 };
    j.visit_block(b);
    j.found
}
/// The lines of a block without a name, leaving its value behind. The block may also stand where the expression starts to compute
fn lift(e: &mut Expr) -> Vec<Stmt> {
    match e {
        Expr::Block(b) if b.label.is_none() && matches!(b.block.stmts.last(), Some(Stmt::Expr(_, None))) => {
            let mut v = std::mem::take(&mut b.block.stmts);
            let Some(Stmt::Expr(x, None)) = v.pop() else { unreachable!() };
            *e = x;
            v
        }
        Expr::Binary(b) if binds_op(&b.op) != 1 => match (lift(&mut b.left), &*b.left) {
            (v, Expr::Lit(_)) if v.is_empty() && binds_op(&b.op) > 4 => lift(&mut b.right),
            (v, _) => v,
        },
        Expr::Cast(c) => lift(&mut c.expr),
        Expr::Reference(c) => lift(&mut c.expr),
        Expr::Unary(c) => lift(&mut c.expr),
        Expr::MethodCall(m) => match (lift(&mut m.receiver), &*m.receiver) {
            (v, Expr::Lit(_)) if v.is_empty() => m.args.first_mut().map_or(v, lift),
            (v, _) => v,
        },
        Expr::If(i) => lift(&mut i.cond),
        Expr::Return(r) => r.expr.as_mut().map_or(Vec::new(), |e| lift(e)),
        Expr::Call(c) => c.args.first_mut().map_or(Vec::new(), lift),
        _ => Vec::new(),
    }
}
impl VisitMut for Lines<'_> {
    fn visit_block_mut(&mut self, b: &mut Block) {
        visit_mut::visit_block_mut(self, b);
        let mut out = Vec::new();
        for mut s in std::mem::take(&mut b.stmts) {
            loop {
                let up = match &mut s {
                    Stmt::Local(l) => l.init.as_mut().map_or(Vec::new(), |i| lift(&mut i.expr)),
                    Stmt::Expr(Expr::Assign(a), _) if ident(&a.left).is_some() => {
                        let n = ident(&a.left).unwrap();
                        let first = match &mut *a.right {
                            Expr::Binary(x) if ident(&x.left).as_ref() == Some(&n) => {
                                let mut inside = HashSet::new();
                                idents(x.right.to_token_stream(), &mut inside);
                                if inside.contains(&n) { Vec::new() } else { lift(&mut x.right) }
                            }
                            e => lift(e),
                        };
                        first
                    }
                    Stmt::Expr(Expr::MethodCall(m), _) if m.method == "push" && ident(&m.receiver).is_some() => lift(&mut m.args[0]),
                    Stmt::Expr(e @ (Expr::Call(_) | Expr::MethodCall(_) | Expr::Return(_) | Expr::If(_)), _) | Stmt::Expr(e, None) => lift(e),
                    _ => Vec::new(),
                };
                if up.is_empty() { break; }
                out.extend(up);
            }
            match s {
                // `{ ..; }` as a line of its own
                Stmt::Expr(Expr::Block(mut b), _) if b.label.is_none() && !matches!(b.block.stmts.last(), Some(Stmt::Expr(_, None))) => {
                    out.append(&mut b.block.stmts);
                    continue;
                }
                x => s = x,
            }
            // another name for the same thing
            if let Stmt::Local(l) = &s {
                if let (Pat::Type(t), Some(i)) = (&l.pat, &l.init) {
                    if let (Pat::Ident(p), Some(old)) = (&*t.pat, ident(&i.expr)) {
                        let new = p.ident.to_string();
                        if old.contains("__l") && new.contains("__l") && !self.changed.contains(&new) && !self.changed.contains(&old) {
                            self.same.push((new, old));
                            continue;
                        }
                    }
                }
            }
            // x = x + y
            if let Stmt::Expr(e @ Expr::Assign(_), _) = &mut s {
                let Expr::Assign(a) = &*e else { unreachable!() };
                if let Expr::Binary(x) = &*a.right {
                    use syn::BinOp::*;
                    let sign: Option<TokenStream> = match x.op { Add(_) => Some(quote::quote!(+=)), Sub(_) => Some(quote::quote!(-=)), Mul(_) => Some(quote::quote!(*=)), Div(_) => Some(quote::quote!(/=)), _ => None };
                    let (l, r) = (&a.left, &x.right);
                    if let (Some(op), true) = (sign, l.to_token_stream().to_string() == x.left.to_token_stream().to_string()) {
                        *e = syn::parse_quote!(#l #op (#r));
                    }
                }
            }
            out.push(s);
        }
        self.once(&mut out);
        self.parts(&mut out);
        self.fields(&mut out);
        b.stmts = out;
    }
    fn visit_expr_mut(&mut self, e: &mut Expr) {
        visit_mut::visit_expr_mut(self, e);
        self.some(e);
    }
    fn visit_expr_for_loop_mut(&mut self, f: &mut syn::ExprForLoop) {
        visit_mut::visit_expr_for_loop_mut(self, f);
        self.each(f);
    }
}

/// Puts back the brackets that the order of the arithmetic needs
struct Brackets;
fn binds_op(o: &syn::BinOp) -> u8 {
    use syn::BinOp::*;
    match o {
        Or(_) => 3,
        And(_) => 4,
        Eq(_) | Ne(_) | Lt(_) | Le(_) | Gt(_) | Ge(_) => 5,
        BitOr(_) => 6,
        BitXor(_) => 7,
        BitAnd(_) => 8,
        Shl(_) | Shr(_) => 9,
        Add(_) | Sub(_) => 10,
        Mul(_) | Div(_) | Rem(_) => 11,
        // `+=` and its like
        _ => 1,
    }
}
fn binds(e: &Expr) -> u8 {
    match e {
        Expr::Closure(_) | Expr::Return(_) | Expr::Break(_) => 0,
        Expr::Assign(_) => 1,
        Expr::Range(_) => 2,
        Expr::Binary(b) => binds_op(&b.op),
        Expr::Cast(_) => 12,
        Expr::Unary(_) | Expr::Reference(_) => 13,
        // these could end a line too early, or be taken for the block of an `if`
        Expr::If(_) | Expr::Block(_) | Expr::Match(_) | Expr::Unsafe(_) | Expr::Loop(_) | Expr::Struct(_) => 0,
        _ => 14,
    }
}
fn hold(e: &mut Expr, least: u8) {
    if binds(e) < least {
        let x = std::mem::replace(e, Expr::PLACEHOLDER);
        *e = Expr::Paren(syn::ExprParen { attrs: Vec::new(), paren_token: Default::default(), expr: Box::new(x) });
    }
}
impl VisitMut for Brackets {
    fn visit_expr_mut(&mut self, e: &mut Expr) {
        // only what this module took away is put back
        while let Expr::Paren(p) = e { *e = std::mem::replace(&mut p.expr, Expr::PLACEHOLDER); }
        visit_mut::visit_expr_mut(self, e);
        let own = binds(e);
        match e {
            // `x += ..`
            Expr::Binary(_) if own == 1 => {}
            Expr::Binary(b) => {
                // `a < b < c` is not Rust, and `<` after a type would open its parameters
                let cast = matches!(b.op, syn::BinOp::Lt(_) | syn::BinOp::Shl(_)) && ends_with_cast(&b.left);
                hold(&mut b.left, if cast { 15 } else if own == 5 { 6 } else { own });
                hold(&mut b.right, own + 1);
            }
            Expr::Cast(c) => hold(&mut c.expr, 12),
            Expr::Unary(u) => hold(&mut u.expr, 13),
            Expr::Reference(r) => if !matches!(*r.expr, Expr::Struct(_)) { hold(&mut r.expr, 13) },
            Expr::MethodCall(m) => hold(&mut m.receiver, 14),
            Expr::Field(m) => hold(&mut m.base, 14),
            Expr::Index(m) => hold(&mut m.expr, 14),
            Expr::Try(m) => hold(&mut m.expr, 14),
            Expr::Call(m) => hold(&mut m.func, 14),
            Expr::Range(r) => for e in [&mut r.start, &mut r.end].into_iter().flatten() { hold(e, 3) },
            Expr::If(i) => if matches!(*i.cond, Expr::Struct(_) | Expr::Block(_)) { hold(&mut i.cond, 1) },
            _ => {}
        }
    }
}
fn ends_with_cast(e: &Expr) -> bool {
    match e {
        Expr::Cast(_) => true,
        Expr::Binary(b) => ends_with_cast(&b.right),
        Expr::Unary(u) => ends_with_cast(&u.expr),
        _ => false,
    }
}

/// The names that are changed, so that they need `mut`
#[derive(Default)]
struct Changed(HashSet<String>);
impl Changed {
    fn root(&mut self, e: &Expr) {
        match e {
            Expr::Path(p) => if let Some(i) = p.path.get_ident() { self.0.insert(i.to_string()); },
            Expr::Field(f) => self.root(&f.base),
            Expr::Index(i) => self.root(&i.expr),
            Expr::Unary(u) => self.root(&u.expr),
            Expr::Paren(p) => self.root(&p.expr),
            Expr::MethodCall(m) => self.root(&m.receiver),
            _ => {}
        }
    }
}
impl Visit<'_> for Changed {
    fn visit_expr(&mut self, e: &Expr) {
        match e {
            Expr::Assign(a) => self.root(&a.left),
            Expr::Binary(b) if binds(e) == 1 => self.root(&b.left),
            Expr::Reference(r) if r.mutability.is_some() => self.root(&r.expr),
            Expr::MethodCall(m) if ["push", "push_str", "extend", "truncate", "reverse", "as_mut", "get_mut", "insert", "remove", "entry", "iter_mut"].contains(&m.method.to_string().as_str()) => self.root(&m.receiver),
            _ => {}
        }
        syn::visit::visit_expr(self, e);
    }
}

/// `name__l12` -> `name`, or `name_2` for the second of that name in one function
struct Bound<'a> {
    uses: HashMap<String, usize>,
    seen: Vec<String>,
    taken: &'a HashSet<String>,
    names: HashMap<String, String>,
}
impl Visit<'_> for Bound<'_> {
    fn visit_pat_ident(&mut self, p: &syn::PatIdent) {
        let full = p.ident.to_string();
        let Some((base, n)) = full.rsplit_once("__l") else { return };
        if base.is_empty() || n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) || self.names.contains_key(&full) { return; }
        let word = crate::rust_out::word(base);
        let word = if ["let", "as", "in", "for", "if", "else", "while", "break", "continue", "return", "true", "false", "fn", "struct", "self", "Self", "unsafe", "extern", "async", "await", "abstract", "become", "do", "override", "priv", "typeof", "unsized", "virtual", "mut", "gen"].contains(&word.as_str()) { format!("{word}_") } else { word };
        let word = if self.uses.get(&full) == Some(&1) && !word.starts_with('_') { format!("_{word}") } else { word };
        let mut new = word.clone();
        let mut k = 1;
        while self.taken.contains(&new) || self.seen.contains(&new) {
            k += 1;
            new = format!("{word}_{k}");
        }
        self.seen.push(new.clone());
        self.names.insert(full, new);
    }
}
struct Rename {
    names: HashMap<String, String>,
    changed: HashSet<String>,
}
impl VisitMut for Rename {
    fn visit_pat_ident_mut(&mut self, p: &mut syn::PatIdent) {
        let n = p.ident.to_string();
        if self.names.contains_key(&n) && !self.changed.contains(&n) { p.mutability = None; }
        visit_mut::visit_pat_ident_mut(self, p);
    }
    fn visit_field_value_mut(&mut self, f: &mut syn::FieldValue) {
        visit_mut::visit_field_value_mut(self, f);
        if ident(&f.expr).is_some_and(|n| matches!(&f.member, syn::Member::Named(m) if *m == n)) { f.colon_token = None; }
    }
    fn visit_ident_mut(&mut self, i: &mut syn::Ident) {
        if let Some(n) = self.names.get(&i.to_string()) { *i = syn::Ident::new(n, i.span()); }
    }
}
