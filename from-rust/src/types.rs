//! What Rust types become in Kinyras, and which of them it cannot say yet.
use crate::world::{Id, Mod, What, World};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Unknown,
    Unit,
    Never,
    Bool,
    /// The Rust name: its range decides what a cast does
    Int(&'static str),
    F32,
    F64,
    Str,
    /// A `char`: a string of one character
    Char,
    /// A string whose parts are names: comparing, sorting and cutting go by the names, not by the letters
    Path,
    /// `serde_json::Value`
    Json,
    Map(Box<Ty>, Box<Ty>),
    Set(Box<Ty>),
    /// `Result`: the answer and the reason
    Res(Box<Ty>, Box<Ty>),
    /// Two or three `f32`. The struct it is in Rust, if it is one
    Vec(Option<Id>, usize),
    List(Box<Ty>),
    /// A list whose length is in its type
    Arr(Box<Ty>, usize),
    Opt(Box<Ty>),
    Tuple(Vec<Ty>),
    Shape(Id),
    /// A closure
    Fn(Vec<Ty>, Box<Ty>),
    /// Kinyras has no such type yet: the missing feature
    No(String),
}

impl Ty {
    pub fn known(&self) -> bool {
        match self {
            Ty::Unknown => false,
            Ty::List(t) | Ty::Opt(t) | Ty::Arr(t, _) => t.known(),
            Ty::Tuple(v) => v.iter().all(Ty::known),
            Ty::Set(k) => k.known(),
            Ty::Map(a, b) | Ty::Res(a, b) => a.known() && b.known(),
            _ => true,
        }
    }
    pub fn float(&self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }
    pub fn int(&self) -> bool {
        matches!(self, Ty::Int(_))
    }
    /// An integer of fewer than 64 bits, which has a type of its own: its name and its bits
    pub fn narrow(&self) -> Option<(&'static str, u32)> {
        match self {
            Ty::Int(n) => match *n {
                "u8" => Some((n, 8)),
                "u16" => Some((n, 16)),
                "u32" | "i32" => Some((n, 32)),
                _ => None,
            },
            _ => None,
        }
    }
    /// What a list or an array holds
    pub fn item(&self) -> Option<&Ty> {
        if let Ty::List(t) | Ty::Arr(t, _) = self { Some(t) } else { None }
    }
    /// Whether a number or a list written in the text needs to be told that it is this
    pub fn told(&self) -> bool {
        match self {
            Ty::Arr(..) => true,
            Ty::List(t) | Ty::Opt(t) => t.told(),
            Ty::Tuple(v) => v.iter().any(Ty::told),
            t => t.narrow().is_some(),
        }
    }
    pub fn unsigned(&self) -> bool {
        matches!(self, Ty::Int(n) if n.starts_with('u'))
    }
    pub fn missing(&self, out: &mut BTreeSet<String>) {
        match self {
            Ty::No(f) => {
                out.insert(f.clone());
            }
            Ty::List(t) | Ty::Opt(t) | Ty::Arr(t, _) => t.missing(out),
            Ty::Tuple(v) => v.iter().for_each(|t| t.missing(out)),
            Ty::Set(k) => k.missing(out),
            Ty::Map(a, b) | Ty::Res(a, b) => [a, b].into_iter().for_each(|t| t.missing(out)),
            Ty::Fn(v, r) => v.iter().chain([&**r]).for_each(|t| t.missing(out)),
            _ => {}
        }
    }
    /// Takes over what the other knows and this does not
    pub fn learn(&mut self, o: &Ty) -> bool {
        match (&mut *self, o) {
            (Ty::Unknown, Ty::Unknown | Ty::Never) => false,
            (Ty::Int(a @ "open"), Ty::Int(b)) if *b != "open" => {
                *a = b;
                true
            }
            (Ty::Unknown, o) => {
                *self = o.clone();
                true
            }
            (Ty::List(a), Ty::List(b)) | (Ty::Opt(a), Ty::Opt(b)) | (Ty::Set(a), Ty::Set(b)) => a.learn(b),
            (Ty::Map(a, b), Ty::Map(c, d)) | (Ty::Res(a, b), Ty::Res(c, d)) => a.learn(c) | b.learn(d),
            (Ty::Arr(a, n), Ty::Arr(b, m)) if n == m => a.learn(b),
            (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => a.iter_mut().zip(b).fold(false, |g, (a, b)| a.learn(b) | g),
            _ => false,
        }
    }
}

pub const INTS: &[&str] = &["usize", "u64", "u32", "i32", "i64", "isize", "u8", "u16"];
const QUEUES: &[&str] = &["VecDeque", "BinaryHeap", "IndexMap"];
const THREADS: &[&str] = &["Mutex", "RwLock", "OnceLock", "LazyLock", "Condvar", "AtomicU64", "AtomicU32", "AtomicUsize", "AtomicBool"];
const FILES: &[&str] = &["File", "SystemTime", "Command", "Child", "Stdio", "TcpStream", "BufReader", "BufWriter", "DirEntry", "Metadata"];
const POINTERS: &[&str] = &["Box", "Rc", "RefCell", "Cell", "Cow", "PhantomData"];

pub struct Sig {
    pub params: Vec<Par>,
    pub ret: Ty,
    /// Missing features of the signature itself
    pub no: BTreeSet<String>,
}
pub struct Par {
    pub pat: syn::Pat,
    pub ty: Ty,
    /// Lent with `&mut`: the caller sees it change
    pub inout: bool,
}

pub struct Types<'a> {
    pub w: &'a World,
    vecs: RefCell<HashMap<Id, Option<usize>>>,
    gaps: RefCell<HashMap<Id, BTreeSet<String>>>,
    /// Which shapes files can hold
    pub datas: RefCell<HashMap<Id, bool>>,
    pub sigs: RefCell<HashMap<Id, std::rc::Rc<Sig>>>,
    asks: RefCell<HashMap<(Id, String), std::rc::Rc<Sig>>>,
}

/// Whether `&mut` is anywhere in a type
fn lent(t: &syn::Type) -> bool {
    struct Look(bool);
    impl syn::visit::Visit<'_> for Look {
        fn visit_type_reference(&mut self, r: &syn::TypeReference) {
            self.0 |= r.mutability.is_some();
            syn::visit::visit_type_reference(self, r);
        }
    }
    let mut l = Look(false);
    syn::visit::Visit::visit_type(&mut l, t);
    l.0
}

pub fn segments(p: &syn::Path) -> Vec<String> {
    p.segments.iter().map(|s| s.ident.to_string()).collect()
}

impl<'a> Types<'a> {
    pub fn new(w: &'a World) -> Types<'a> {
        Types { w, vecs: Default::default(), gaps: Default::default(), datas: Default::default(), sigs: Default::default(), asks: Default::default() }
    }

    /// A struct of `x, y` or `x, y, z`, all `f32`, is a v2 or a v3
    pub fn vec(&self, id: Id) -> Option<usize> {
        if let Some(v) = self.vecs.borrow().get(&id) {
            return *v;
        }
        let What::Struct(s) = &self.w.items[id].what else { return None };
        let n: Vec<String> = s.fields.iter().filter(|f| matches!(&f.ty, syn::Type::Path(p) if p.path.is_ident("f32"))).filter_map(|f| f.ident.as_ref().map(|i| i.to_string())).collect();
        let r = (n.len() == s.fields.len() && (n == ["x", "y"] || n == ["x", "y", "z"])).then_some(n.len());
        self.vecs.borrow_mut().insert(id, r);
        r
    }

    pub fn vec_like(&self, id: Id) -> Option<usize> {
        if matches!(self.w.items[id].what, What::Struct(_)) { self.vec(id) } else { None }
    }
    pub fn named(&self, id: Id) -> Ty {
        self.vec(id).map_or(Ty::Shape(id), |n| Ty::Vec(Some(id), n))
    }

    pub fn ty(&self, at: &Mod, me: Option<&syn::Type>, t: &syn::Type) -> Ty {
        self.deep(at, me, t, 0)
    }
    fn deep(&self, at: &Mod, me: Option<&syn::Type>, t: &syn::Type, deep: usize) -> Ty {
        let go = |t: &syn::Type| self.deep(at, me, t, deep + 1);
        if deep > 24 {
            return Ty::No("recursion".into());
        }
        match t {
            syn::Type::Reference(r) => go(&r.elem),
            syn::Type::Paren(p) => go(&p.elem),
            syn::Type::Group(p) => go(&p.elem),
            syn::Type::Never(_) => Ty::Never,
            syn::Type::Infer(_) => Ty::Unknown,
            syn::Type::Tuple(t) if t.elems.is_empty() => Ty::Unit,
            syn::Type::Tuple(t) => Ty::Tuple(t.elems.iter().map(go).collect()),
            syn::Type::Slice(s) => Ty::List(Box::new(go(&s.elem))),
            syn::Type::Array(a) => match (go(&a.elem), self.len(at, me, &a.len, 0)) {
                (Ty::F32, Some(n @ (2 | 3))) => Ty::Vec(None, n),
                (t @ Ty::No(_), _) => t,
                (t, Some(n @ 1..=65536)) => Ty::Arr(Box::new(t), n),
                (_, Some(_)) => Ty::No("arrays of no items or of more than 65,536".into()),
                _ => Ty::No("arrays whose length is not a plain number".into()),
            },
            syn::Type::ImplTrait(syn::TypeImplTrait { bounds, .. }) | syn::Type::TraitObject(syn::TypeTraitObject { bounds, .. }) => bounds.iter().find_map(|b| self.bound(at, me, b)).unwrap_or(Ty::No("traits".into())),
            syn::Type::Path(p) if p.qself.is_none() => self.path(at, me, &p.path, deep),
            syn::Type::Ptr(_) | syn::Type::BareFn(_) => Ty::No("system calls".into()),
            _ => Ty::No("traits".into()),
        }
    }
    /// The length of an array: numbers, constants and sums of them
    pub fn len(&self, at: &Mod, me: Option<&syn::Type>, e: &syn::Expr, deep: usize) -> Option<usize> {
        if deep > 12 {
            return None;
        }
        let go = |e: &syn::Expr| self.len(at, me, e, deep + 1);
        match e {
            syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(i), .. }) => i.base10_parse().ok(),
            syn::Expr::Paren(p) => go(&p.expr),
            syn::Expr::Group(p) => go(&p.expr),
            syn::Expr::Cast(p) => go(&p.expr),
            syn::Expr::Binary(b) => {
                let (x, y) = (go(&b.left)?, go(&b.right)?);
                match b.op {
                    syn::BinOp::Add(_) => x.checked_add(y),
                    syn::BinOp::Sub(_) => x.checked_sub(y),
                    syn::BinOp::Mul(_) => x.checked_mul(y),
                    syn::BinOp::Div(_) => x.checked_div(y),
                    syn::BinOp::Shl(_) => x.checked_shl(y as u32),
                    _ => None,
                }
            }
            syn::Expr::Path(p) => {
                let v = segments(&p.path);
                let id = self.w.item(at, &v, |w| matches!(w, What::Const { .. })).or_else(|| {
                    let (last, before) = v.split_last()?;
                    let o = if before == ["Self"] { me?.clone() } else { syn::parse_str(&before.join("::")).ok()? };
                    let (Ty::Shape(o) | Ty::Vec(Some(o), _)) = self.ty(at, me, &o) else { return None };
                    self.w.methods.get(&(o, last.clone()))?.iter().find(|m| matches!(self.w.items[**m].what, What::Const { .. })).copied()
                })?;
                let i = &self.w.items[id];
                let What::Const { value, owner, .. } = &i.what else { return None };
                self.len(&i.at, owner.as_deref(), value, deep + 1)
            }
            _ => None,
        }
    }
    /// What a value with this bound is taken for
    fn bound(&self, at: &Mod, me: Option<&syn::Type>, b: &syn::TypeParamBound) -> Option<Ty> {
        if let Some(t) = self.closure(at, me, b) {
            return Some(t);
        }
        let syn::TypeParamBound::Trait(b) = b else { return None };
        let s = b.path.segments.last()?;
        if let (true, syn::PathArguments::AngleBracketed(a)) = (["Into", "AsRef"].contains(&s.ident.to_string().as_str()), &s.arguments) {
            let syn::GenericArgument::Type(t) = a.args.first()? else { return None };
            return Some(self.ty(at, me, t)).filter(|t| matches!(t, Ty::Str | Ty::Path));
        }
        // what can be written is mostly given as text. The checker refuses the calls that give something else
        if ["Display", "ToString"].contains(&s.ident.to_string().as_str()) {
            return Some(Ty::Str);
        }
        let id = self.w.item(at, &segments(&b.path), |w| matches!(w, What::Trait(_)))?;
        Some(Ty::Shape(id))
    }
    /// `Fn(A, B) -> C`
    pub fn closure(&self, at: &Mod, me: Option<&syn::Type>, b: &syn::TypeParamBound) -> Option<Ty> {
        let syn::TypeParamBound::Trait(b) = b else { return None };
        let s = b.path.segments.last()?;
        if !["Fn", "FnMut", "FnOnce"].contains(&s.ident.to_string().as_str()) {
            return None;
        }
        let syn::PathArguments::Parenthesized(a) = &s.arguments else { return None };
        // what is lent to a closure to change has no counterpart
        if a.inputs.iter().any(|t| matches!(t, syn::Type::Reference(r) if r.mutability.is_some())) {
            return Some(Ty::No("closures that change what they are given".into()));
        }
        let r = match &a.output {
            syn::ReturnType::Default => Ty::Unit,
            syn::ReturnType::Type(_, t) => self.ty(at, me, t),
        };
        Some(Ty::Fn(a.inputs.iter().map(|t| self.ty(at, me, t)).collect(), Box::new(r)))
    }
    fn path(&self, at: &Mod, me: Option<&syn::Type>, p: &syn::Path, deep: usize) -> Ty {
        let last = p.segments.last().unwrap();
        let n = last.ident.to_string();
        let arg = |k: usize| match &last.arguments {
            syn::PathArguments::AngleBracketed(a) => a.args.iter().filter_map(|a| if let syn::GenericArgument::Type(t) = a { Some(self.deep(at, me, t, deep + 1)) } else { None }).nth(k),
            _ => None,
        };
        let no = |s: &str| Ty::No(s.into());
        if p.segments.len() == 1 {
            match n.as_str() {
                "bool" => return Ty::Bool,
                "f32" => return Ty::F32,
                "f64" => return Ty::F64,
                "str" | "String" => return Ty::Str,
                "i8" | "i16" | "u128" | "i128" => return no("integers of 8, 16 and 128 bits with a sign"),
                "char" => return Ty::Char,
                "Vec" => return Ty::List(Box::new(arg(0).unwrap_or(Ty::Unknown))),
                "Option" => return Ty::Opt(Box::new(arg(0).unwrap_or(Ty::Unknown))),
                "Self" => return me.map_or(no("traits"), |t| self.deep(at, None, t, deep + 1)),
                _ => {}
            }
            if let Some(i) = INTS.iter().find(|i| **i == n) {
                return Ty::Int(i);
            }
        }
        if let Some(id) = self.w.item(at, &segments(p), |w| matches!(w, What::Struct(_) | What::Enum(_) | What::Alias(_) | What::Trait(_))) {
            let i = &self.w.items[id];
            return match &i.what {
                What::Alias(a) if a.generics.params.is_empty() => self.deep(&i.at, None, &a.ty, deep + 1),
                // `type Result<T> = std::result::Result<T, Why>`
                What::Alias(a) if n == "Result" => match (arg(0), &*a.ty) {
                    (Some(t), syn::Type::Path(q)) => match &q.path.segments.last().unwrap().arguments {
                        syn::PathArguments::AngleBracketed(v) => match v.args.iter().nth(1) {
                            Some(syn::GenericArgument::Type(e)) => Ty::Res(Box::new(t), Box::new(self.reason(&i.at, None, e, deep))),
                            _ => no("generics"),
                        },
                        _ => no("generics"),
                    },
                    _ => no("generics"),
                },
                What::Alias(_) => no("generics"),
                What::Struct(_) | What::Enum(_) => self.named(id),
                What::Trait(_) => Ty::Shape(id),
                _ => no("traits"),
            };
        }
        let path = segments(p);
        if self.w.outside(at, &path, "serde_json", "Value") {
            return Ty::Json;
        }
        if self.w.outside(at, &path, "serde_json", "Map") {
            return Ty::Map(Box::new(Ty::Str), Box::new(Ty::Json));
        }
        // an error of a library is what it says
        let from = if p.segments.len() > 1 { p.segments[0].ident.to_string() } else { String::new() };
        match n.as_str() {
            "Error" if ["serde_json", "toml", "anyhow", "io"].contains(&from.as_str()) => Ty::Str,
            "ParseIntError" | "ParseFloatError" | "ParseBoolError" => Ty::Str,
            "HashMap" | "BTreeMap" | "FxHashMap" | "HashSet" | "BTreeSet" | "FxHashSet" if arg(0) == Some(Ty::Path) => no("paths as keys"),
            "HashMap" | "BTreeMap" | "FxHashMap" => Ty::Map(Box::new(arg(0).unwrap_or(Ty::Unknown)), Box::new(arg(1).unwrap_or(Ty::Unknown))),
            "HashSet" | "BTreeSet" | "FxHashSet" => Ty::Set(Box::new(arg(0).unwrap_or(Ty::Unknown))),
            _ if QUEUES.contains(&n.as_str()) => no("queues"),
            // one value that many hold: the same as a copy of it for each
            "Arc" => arg(0).unwrap_or(Ty::Unknown),
            "Box" if matches!(arg(0), Some(Ty::Shape(i)) if matches!(self.w.items[i].what, What::Trait(_))) => arg(0).unwrap(),
            _ if THREADS.contains(&n.as_str()) => no("threads and shared state"),
            "Path" | "PathBuf" => Ty::Path,
            "OsStr" | "OsString" => Ty::Str,
            // seconds
            "Instant" | "Duration" => Ty::F64,
            _ if FILES.contains(&n.as_str()) => no("open files, processes, streams"),
            _ if POINTERS.contains(&n.as_str()) => no("Box, Rc, Cell"),
            "Result" if p.segments.len() > 1 && p.segments[p.segments.len() - 2].ident == "io" => Ty::Res(Box::new(arg(0).unwrap_or(Ty::Unknown)), Box::new(Ty::Str)),
            "Result" if p.segments.len() > 1 && p.segments[p.segments.len() - 2].ident == "fmt" => no("traits"),
            "Result" => {
                let e = match &last.arguments {
                    syn::PathArguments::AngleBracketed(a) => a.args.iter().filter_map(|a| if let syn::GenericArgument::Type(t) = a { Some(self.reason(at, me, t, deep)) } else { None }).nth(1),
                    _ => None,
                };
                Ty::Res(Box::new(arg(0).unwrap_or(Ty::Unknown)), Box::new(e.unwrap_or(Ty::Str)))
            }
            "Vec" => Ty::List(Box::new(arg(0).unwrap_or(Ty::Unknown))),
            "Option" => Ty::Opt(Box::new(arg(0).unwrap_or(Ty::Unknown))),
            _ if n.len() <= 2 => no("generics"),
            _ => no("types of outside crates"),
        }
    }

    /// The type of a reason. An error of `anyhow` and a boxed one are their text
    fn reason(&self, at: &Mod, me: Option<&syn::Type>, t: &syn::Type, deep: usize) -> Ty {
        if let syn::Type::Path(p) = t {
            let v = segments(&p.path);
            let last = v.last().unwrap().as_str();
            if last == "Error" && (v.len() == 1 && self.w.item(at, &v, |_| true).is_none() || v[0] == "anyhow" || v.len() > 1 && v[v.len() - 2] == "io") || last == "Box" && !matches!(&p.path.segments.last().unwrap().arguments, syn::PathArguments::AngleBracketed(a) if matches!(a.args.first(), Some(syn::GenericArgument::Type(syn::Type::Path(_))))) {
                return Ty::Str;
            }
        }
        self.deep(at, me, t, deep + 1)
    }

    /// The missing features of a shape and of everything it holds
    pub fn gaps(&self, id: Id) -> BTreeSet<String> {
        if let Some(g) = self.gaps.borrow().get(&id) {
            return g.clone();
        }
        let mut out = BTreeSet::new();
        self.visit(id, &mut HashSet::new(), &mut out);
        self.gaps.borrow_mut().insert(id, out.clone());
        out
    }
    fn visit(&self, id: Id, seen: &mut HashSet<Id>, out: &mut BTreeSet<String>) {
        if !seen.insert(id) || self.vec(id).is_some() {
            return;
        }
        let i = &self.w.items[id];
        let g = match &i.what {
            What::Struct(s) => &s.generics,
            What::Enum(s) => &s.generics,
            What::Trait(t) => {
                let only = t.items.iter().all(|i| matches!(i, syn::TraitItem::Fn(_)));
                let above = t.supertraits.iter().all(|b| matches!(b, syn::TypeParamBound::Lifetime(_)) || matches!(b, syn::TypeParamBound::Trait(b) if ["Send", "Sync", "Debug", "Clone", "Copy", "Sized"].contains(&b.path.segments.last().unwrap().ident.to_string().as_str())));
                if !only || !above || !t.generics.params.is_empty() {
                    out.insert("traits with types, constants or other traits".into());
                }
                for f in self.promises(id) {
                    let s = self.asked(id, f);
                    s.params.iter().map(|p| &p.ty).chain([&s.ret]).for_each(|t| self.inside(t, seen, out));
                    out.extend(s.no);
                }
                return;
            }
            _ => return,
        };
        // what a shape borrows becomes a copy. What it may change somewhere else cannot
        let fields: Vec<&syn::Field> = match &i.what {
            What::Struct(s) => s.fields.iter().collect(),
            What::Enum(s) => s.variants.iter().flat_map(|v| &v.fields).collect(),
            _ => Vec::new(),
        };
        if fields.iter().any(|f| lent(&f.ty)) {
            out.insert("shapes that hold a place to change (&mut)".into());
        }
        if g.params.iter().any(|p| !matches!(p, syn::GenericParam::Lifetime(_))) {
            out.insert("generics".into());
        }
        if matches!(&i.what, What::Struct(s) if s.fields.is_empty()) {
            out.insert("shapes without fields".into());
        }
        for (_, t) in self.fields(id) {
            self.inside(&t, seen, out);
        }
    }
    fn inside(&self, t: &Ty, seen: &mut HashSet<Id>, out: &mut BTreeSet<String>) {
        t.missing(out);
        match t {
            Ty::Shape(i) => self.visit(*i, seen, out),
            Ty::List(t) | Ty::Opt(t) | Ty::Arr(t, _) => self.inside(t, seen, out),
            Ty::Tuple(v) => v.iter().for_each(|t| self.inside(t, seen, out)),
            Ty::Set(k) => self.inside(k, seen, out),
            Ty::Map(a, b) | Ty::Res(a, b) => [a, b].into_iter().for_each(|t| self.inside(t, seen, out)),
            Ty::Fn(..) => {
                out.insert("closures that are kept".into());
            }
            _ => {}
        }
    }
    pub fn needs(&self, t: &Ty) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if !matches!(t, Ty::Fn(..)) {
            self.inside(t, &mut HashSet::new(), &mut out);
        }
        t.missing(&mut out);
        out
    }

    /// Names and types of all fields. Those of an enum are written `Alternative.field`
    pub fn fields(&self, id: Id) -> Vec<(String, Ty)> {
        let i = &self.w.items[id];
        let of = |f: &syn::Fields, before: &str| -> Vec<(String, Ty)> {
            f.iter().enumerate().map(|(k, f)| (format!("{before}{}", f.ident.as_ref().map_or(k.to_string(), |i| i.to_string())), self.ty(&i.at, None, &f.ty))).collect()
        };
        match &i.what {
            What::Struct(s) => of(&s.fields, ""),
            What::Enum(e) => e.variants.iter().flat_map(|v| of(&v.fields, &format!("{}.", v.ident))).collect(),
            _ => Vec::new(),
        }
    }
    pub fn field(&self, id: Id, name: &str) -> Option<Ty> {
        self.fields(id).into_iter().find(|f| f.0 == name).map(|f| f.1)
    }

    /// Every shape a type is made of
    pub fn shapes(&self, t: &Ty, out: &mut BTreeSet<Id>) {
        match t {
            Ty::Shape(i) => {
                if out.insert(*i) {
                    self.fields(*i).iter().for_each(|f| self.shapes(&f.1, out));
                }
            }
            Ty::Vec(Some(i), _) => {
                out.insert(*i);
            }
            Ty::List(t) | Ty::Opt(t) | Ty::Arr(t, _) => self.shapes(t, out),
            Ty::Tuple(v) => v.iter().for_each(|t| self.shapes(t, out)),
            Ty::Set(k) => self.shapes(k, out),
            Ty::Map(a, b) | Ty::Res(a, b) => [a, b].into_iter().for_each(|t| self.shapes(t, out)),
            _ => {}
        }
    }

    /// The functions that a trait asks for
    pub fn promises(&self, id: Id) -> Vec<&'a syn::TraitItemFn> {
        let w: &'a World = self.w;
        let What::Trait(t) = &w.items[id].what else { return Vec::new() };
        t.items.iter().filter_map(|i| if let syn::TraitItem::Fn(f) = i { Some(f) } else { None }).collect()
    }
    /// How one of them is called
    pub fn promise(&self, id: Id, name: &str) -> Option<std::rc::Rc<Sig>> {
        let k = (id, name.to_string());
        if let Some(s) = self.asks.borrow().get(&k) {
            return Some(s.clone());
        }
        let f = self.promises(id).into_iter().find(|f| f.sig.ident == name)?;
        let s = std::rc::Rc::new(self.whole(self.asked(id, f)));
        self.asks.borrow_mut().insert(k, s.clone());
        Some(s)
    }
    /// With the missing features of the types
    fn whole(&self, mut s: Sig) -> Sig {
        for t in s.params.iter().map(|p| &p.ty).chain([&s.ret]) {
            s.no.extend(self.needs(t));
        }
        s
    }
    fn asked(&self, id: Id, f: &syn::TraitItemFn) -> Sig {
        let i = &self.w.items[id];
        let me: syn::Type = syn::parse_str(&i.name).unwrap();
        let mut s = self.sig_of(&i.at, &f.sig, Some(&me));
        let own = |t: &syn::Type| quote::ToTokens::to_token_stream(t).to_string().split(' ').any(|w| w == "Self");
        if f.sig.inputs.iter().any(|a| matches!(a, syn::FnArg::Typed(t) if own(&t.ty))) || matches!(&f.sig.output, syn::ReturnType::Type(_, t) if own(t)) || f.sig.receiver().is_none() {
            s.no.insert("traits with types, constants or other traits".into());
        }
        s
    }

    pub fn sig(&self, id: Id) -> std::rc::Rc<Sig> {
        if let Some(s) = self.sigs.borrow().get(&id) {
            return s.clone();
        }
        let i = &self.w.items[id];
        let (g, me, of) = match &i.what {
            What::Fn(f) => (&f.sig, None, None),
            What::Method { owner, f, of, .. } => (&f.sig, Some(&**owner), of.as_ref()),
            _ => unreachable!(),
        };
        let mut s = self.whole(self.sig_of(&i.at, g, me));
        if matches!(&i.what, What::Method { generic: true, .. }) {
            s.no.insert("generics".into());
        }
        if of.is_some_and(|t| !["Default", "Add", "Sub", "Mul", "Div", "Neg", "AddAssign", "SubAssign", "MulAssign", "DivAssign", "From", "Rem"].contains(&t.segments.last().unwrap().ident.to_string().as_str()) && self.w.item(&i.at, &segments(t), |w| matches!(w, What::Trait(_))).is_none()) {
            s.no.insert("traits".into());
        }
        let s = std::rc::Rc::new(s);
        self.sigs.borrow_mut().insert(id, s.clone());
        s
    }
    fn sig_of(&self, at: &Mod, g: &syn::Signature, me: Option<&syn::Type>) -> Sig {
        let mut no = BTreeSet::new();
        // `F: Fn(f32) -> f32` is a parameter of type `any`
        let mut bounds: HashMap<String, Ty> = HashMap::new();
        let all = g.generics.params.iter().filter_map(|p| if let syn::GenericParam::Type(t) = p { Some((t.ident.to_string(), &t.bounds)) } else { None });
        let more = g.generics.where_clause.iter().flat_map(|w| &w.predicates).filter_map(|p| match p {
            syn::WherePredicate::Type(t) => if let syn::Type::Path(p) = &t.bounded_ty { Some((p.path.get_ident()?.to_string(), &t.bounds)) } else { None },
            _ => None,
        });
        for (n, b) in all.chain(more) {
            if let Some(t) = b.iter().find_map(|b| self.bound(at, me, b)) {
                bounds.insert(n, t);
            }
        }
        for p in &g.generics.params {
            match p {
                syn::GenericParam::Type(t) if !bounds.contains_key(&t.ident.to_string()) => _ = no.insert("generics".to_string()),
                syn::GenericParam::Const(_) => _ = no.insert("generics".to_string()),
                _ => {}
            }
        }
        if g.unsafety.is_some() || g.abi.is_some() {
            no.insert("system calls".into());
        }
        let mut params = Vec::new();
        for a in &g.inputs {
            match a {
                syn::FnArg::Receiver(r) => {
                    let ty = me.map_or(Ty::No("traits".into()), |t| self.ty(at, None, t));
                    let own = r.mutability.is_some() && r.reference.is_none();
                    params.push(Par { pat: if own { syn::parse_quote!(mut self) } else { syn::parse_quote!(self) }, ty, inout: r.mutability.is_some() && r.reference.is_some() });
                }
                syn::FnArg::Typed(t) => {
                    let mut inout = matches!(&*t.ty, syn::Type::Reference(r) if r.mutability.is_some());
                    let mut own = &*t.ty;
                    while let syn::Type::Reference(r) = own {
                        own = &r.elem;
                    }
                    let ty = match own {
                        syn::Type::Path(p) if p.path.get_ident().is_some_and(|i| bounds.contains_key(&i.to_string())) => bounds[&p.path.get_ident().unwrap().to_string()].clone(),
                        t => self.ty(at, me, t),
                    };
                    inout &= !matches!(ty, Ty::Fn(..));
                    params.push(Par { pat: (*t.pat).clone(), ty, inout });
                }
            }
        }
        let ret = match &g.output {
            syn::ReturnType::Default => Ty::Unit,
            syn::ReturnType::Type(_, t) => {
                if matches!(&**t, syn::Type::Reference(r) if r.mutability.is_some()) {
                    no.insert("giving back a place to change".into());
                }
                self.ty(at, me, t)
            }
        };
        if matches!(ret, Ty::Fn(..)) {
            no.insert("closures that are kept".into());
        }
        Sig { params, ret, no }
    }
}
