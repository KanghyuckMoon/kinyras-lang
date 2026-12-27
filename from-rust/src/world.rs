//! Reads a Rust workspace: every item with the module it lives in, and what a path written in a module means.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use syn::spanned::Spanned;

pub type Id = usize;

/// A crate and the modules inside it: `["pap_math", "vec"]`
pub type Mod = Vec<String>;

pub enum What {
    Fn(Box<syn::ItemFn>),
    /// A function inside `impl`. The type, the trait and the block's own generics
    Method { owner: Box<syn::Type>, of: Option<syn::Path>, output: Option<Box<syn::Type>>, generic: bool, f: Box<syn::ImplItemFn> },
    Struct(Box<syn::ItemStruct>),
    Enum(Box<syn::ItemEnum>),
    Const { ty: Box<syn::Type>, value: Box<syn::Expr>, owner: Option<Box<syn::Type>> },
    Alias(Box<syn::ItemType>),
    Trait(Box<syn::ItemTrait>),
    /// That a type has a trait. Its functions are items of their own
    Impl { owner: Box<syn::Type>, of: syn::Path },
    /// Its name is known, but nothing of it can be used: a static
    Other(&'static str),
}

pub struct Item {
    pub name: String,
    pub at: Mod,
    pub file: usize,
    pub what: What,
    /// Lines from 1, as `(first, last)`
    pub lines: (usize, usize),
    /// Where it begins and ends
    pub span: proc_macro2::Span,
    /// A macro made it: its text is not in the file
    pub made: bool,
}

#[derive(Default)]
pub struct Scope {
    pub items: HashMap<String, Vec<Id>>,
    pub uses: HashMap<String, Vec<String>>,
    pub globs: Vec<Vec<String>>,
}

pub struct File {
    pub path: PathBuf,
    pub krate: String,
    pub text: String,
}

#[derive(Default)]
pub struct World {
    pub files: Vec<File>,
    pub items: Vec<Item>,
    pub scopes: HashMap<Mod, Scope>,
    /// Functions inside `impl`, by the item of the type and the name
    pub methods: HashMap<(Id, String), Vec<Id>>,
    /// The traits that a type has, and where it says so
    pub traits: HashMap<Id, Vec<(Id, Id)>>,
    pub crates: BTreeMap<String, PathBuf>,
    /// The macros of every file
    pub rules: Vec<crate::macros::Rules>,
    found: RefCell<HashMap<(Mod, Vec<String>), Vec<Id>>>,
}

enum Target {
    Item(Id),
    Mod(Mod),
}

pub fn is_test(a: &[syn::Attribute]) -> bool {
    a.iter().any(|a| a.path().is_ident("test") || a.path().is_ident("cfg") && matches!(&a.meta, syn::Meta::List(l) if l.tokens.to_string().contains("test") && !l.tokens.to_string().contains("not")))
}

fn rust_files(d: &Path, out: &mut Vec<PathBuf>) {
    let mut v: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// The crates below a folder: every `Cargo.toml` next to a `src`
fn crates(d: &Path, out: &mut Vec<PathBuf>) {
    if d.join("Cargo.toml").exists() && d.join("src").exists() {
        out.push(d.into());
        return;
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "target" && !n.to_string_lossy().starts_with('.'))).collect();
    v.sort();
    v.iter().for_each(|p| crates(p, out));
}

fn package(dir: &Path) -> Option<String> {
    let t = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
    let mut part = String::new();
    let mut name = None;
    for l in t.lines().map(str::trim) {
        if l.starts_with('[') {
            part = l.into();
        } else if let Some(v) = l.strip_prefix("name").map(str::trim_start).and_then(|l| l.strip_prefix('=')) {
            let v = v.split('#').next().unwrap().trim().trim_matches('"').to_string();
            if part == "[lib]" {
                return Some(v);
            }
            if part == "[package]" {
                name = Some(v.replace('-', "_"));
            }
        }
    }
    name
}

impl World {
    /// Reads every crate below the folders
    pub fn read(dirs: &[PathBuf]) -> World {
        let mut w = World::default();
        let mut all = Vec::new();
        dirs.iter().for_each(|d| crates(d, &mut all));
        for dir in all {
            let Some(krate) = package(&dir) else { continue };
            w.crates.insert(krate.clone(), dir.clone());
            let src = dir.join("src");
            let mut files = Vec::new();
            rust_files(&src, &mut files);
            for path in files {
                let text = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
                // already written in Kinyras
                if text.starts_with("// @kin ") || text.starts_with("// Written by Kinyras") {
                    continue;
                }
                let rel = path.strip_prefix(&src).unwrap().with_extension("");
                let mut at: Mod = rel.iter().map(|x| x.to_string_lossy().into_owned()).collect();
                if at.last().is_some_and(|x| x == "tests") || at.first().is_some_and(|x| x == "bin") {
                    continue;
                }
                if at.last().is_some_and(|x| ["mod", "lib", "main"].contains(&x.as_str())) {
                    at.pop();
                }
                at.insert(0, krate.clone());
                let Ok(tree) = syn::parse_file(&text) else {
                    eprintln!("not read: {}", path.display());
                    continue;
                };
                if is_test(&tree.attrs) {
                    continue;
                }
                w.files.push(File { path, krate: krate.clone(), text });
                let file = w.files.len() - 1;
                let mut r = crate::macros::Rules::default();
                tree.items.iter().for_each(|i| if let syn::Item::Macro(m) = i { r.learn(m) });
                w.rules.push(r);
                w.scope(file, &at, tree.items);
            }
        }
        w.link();
        w
    }

    fn put(&mut self, file: usize, at: &Mod, name: String, span: proc_macro2::Span, what: What) -> Id {
        self.items.push(Item { name: name.clone(), at: at.clone(), file, what, lines: (span.start().line, span.end().line), span, made: false });
        let id = self.items.len() - 1;
        if !matches!(self.items[id].what, What::Method { .. } | What::Impl { .. } | What::Const { owner: Some(_), .. }) {
            self.scopes.entry(at.clone()).or_default().items.entry(name).or_default().push(id);
        }
        id
    }

    fn scope(&mut self, file: usize, at: &Mod, items: Vec<syn::Item>) {
        self.scopes.entry(at.clone()).or_default();
        for i in items {
            let s = i.span();
            match i {
                syn::Item::Use(u) => self.uses(at, &u.tree, Vec::new()),
                syn::Item::Fn(f) if !is_test(&f.attrs) => {
                    self.put(file, at, f.sig.ident.to_string(), s, What::Fn(Box::new(f)));
                }
                syn::Item::Struct(x) if !is_test(&x.attrs) => {
                    self.put(file, at, x.ident.to_string(), s, What::Struct(Box::new(x)));
                }
                syn::Item::Enum(x) if !is_test(&x.attrs) => {
                    self.put(file, at, x.ident.to_string(), s, What::Enum(Box::new(x)));
                }
                syn::Item::Const(c) if !is_test(&c.attrs) && c.ident != "_" => {
                    self.put(file, at, c.ident.to_string(), s, What::Const { ty: c.ty, value: c.expr, owner: None });
                }
                syn::Item::Type(t) if !is_test(&t.attrs) => {
                    self.put(file, at, t.ident.to_string(), s, What::Alias(Box::new(t)));
                }
                syn::Item::Static(x) => {
                    self.put(file, at, x.ident.to_string(), s, What::Other("threads and shared state"));
                }
                syn::Item::Trait(x) => {
                    self.put(file, at, x.ident.to_string(), s, What::Trait(Box::new(x)));
                }
                syn::Item::Mod(m) if !is_test(&m.attrs) => {
                    if let Some((_, v)) = m.content {
                        let mut at = at.clone();
                        at.push(m.ident.to_string());
                        self.scope(file, &at, v);
                    }
                }
                syn::Item::Impl(b) if !is_test(&b.attrs) => {
                    let of = b.trait_.map(|t| t.1);
                    let generic = b.generics.params.iter().any(|p| !matches!(p, syn::GenericParam::Lifetime(_)));
                    if let Some(of) = of.clone().filter(|_| !generic) {
                        self.put(file, at, of.segments.last().unwrap().ident.to_string(), s, What::Impl { owner: b.self_ty.clone(), of });
                    }
                    let output = b.items.iter().find_map(|x| if let syn::ImplItem::Type(t) = x { (t.ident == "Output").then(|| Box::new(t.ty.clone())) } else { None });
                    for x in b.items {
                        let s = x.span();
                        match x {
                            syn::ImplItem::Fn(f) if !is_test(&f.attrs) => {
                                self.put(file, at, f.sig.ident.to_string(), s, What::Method { owner: b.self_ty.clone(), of: of.clone(), output: output.clone(), generic, f: Box::new(f) });
                            }
                            syn::ImplItem::Const(c) => {
                                self.put(file, at, c.ident.to_string(), s, What::Const { ty: Box::new(c.ty), value: Box::new(c.expr), owner: Some(b.self_ty.clone()) });
                            }
                            _ => {}
                        }
                    }
                }
                syn::Item::Macro(m) if m.ident.is_none() => {
                    let made = m.mac.path.get_ident().and_then(|n| self.rules[file].unfold(&n.to_string(), m.mac.tokens.clone()));
                    if let Some(f) = made.and_then(|t| syn::parse2::<syn::File>(t).ok()) {
                        let from = self.items.len();
                        self.scope(file, at, f.items);
                        self.items[from..].iter_mut().for_each(|i| (i.lines, i.span, i.made) = ((s.start().line, s.end().line), s, true));
                    }
                }
                _ => {}
            }
        }
    }

    fn uses(&mut self, at: &Mod, t: &syn::UseTree, mut path: Vec<String>) {
        match t {
            syn::UseTree::Path(p) => {
                path.push(p.ident.to_string());
                self.uses(at, &p.tree, path);
            }
            syn::UseTree::Group(g) => g.items.iter().for_each(|t| self.uses(at, t, path.clone())),
            syn::UseTree::Name(n) => {
                let mut name = n.ident.to_string();
                if name == "self" {
                    name = path.last().cloned().unwrap_or_default();
                } else {
                    path.push(name.clone());
                }
                self.scopes.get_mut(at).unwrap().uses.insert(name, path);
            }
            syn::UseTree::Rename(n) => {
                if n.ident != "self" {
                    path.push(n.ident.to_string());
                }
                self.scopes.get_mut(at).unwrap().uses.insert(n.rename.to_string(), path);
            }
            syn::UseTree::Glob(_) => self.scopes.get_mut(at).unwrap().globs.push(path),
        }
    }

    /// Puts the functions of every `impl` with their type
    fn link(&mut self) {
        let mut m: HashMap<(Id, String), Vec<Id>> = HashMap::new();
        for (id, i) in self.items.iter().enumerate() {
            let owner = match &i.what {
                What::Method { owner, .. } | What::Const { owner: Some(owner), .. } => owner,
                _ => continue,
            };
            if let syn::Type::Path(p) = &**owner {
                let path: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
                if let Some(o) = self.item(&i.at, &path, |w| matches!(w, What::Struct(_) | What::Enum(_))) {
                    m.entry((o, i.name.clone())).or_default().push(id);
                }
            }
        }
        self.methods = m;
        let mut m: HashMap<Id, Vec<(Id, Id)>> = HashMap::new();
        for (id, i) in self.items.iter().enumerate() {
            let What::Impl { owner, of } = &i.what else { continue };
            let syn::Type::Path(p) = &**owner else { continue };
            let find = |p: &syn::Path, f: fn(&What) -> bool| self.item(&i.at, &p.segments.iter().map(|s| s.ident.to_string()).collect::<Vec<_>>(), f);
            if let (Some(o), Some(t)) = (find(&p.path, |w| matches!(w, What::Struct(_) | What::Enum(_))), find(of, |w| matches!(w, What::Trait(_)))) {
                m.entry(o).or_default().push((t, id));
            }
        }
        self.traits = m;
    }

    /// What a name means in a module: its own items first, then what it brings in, then crates
    fn lookup(&self, at: &[String], name: &str, seen: &mut HashSet<(Mod, String)>) -> Vec<Target> {
        let Some(s) = self.scopes.get(at) else { return Vec::new() };
        if !seen.insert((at.to_vec(), name.into())) {
            return Vec::new();
        }
        let mut v: Vec<Target> = s.items.get(name).into_iter().flatten().map(|i| Target::Item(*i)).collect();
        let child: Mod = at.iter().cloned().chain([name.to_string()]).collect();
        if self.scopes.contains_key(&child) {
            v.push(Target::Mod(child));
        }
        if let Some(u) = s.uses.get(name) {
            v.extend(self.walk(at, u, seen));
        }
        if v.is_empty() {
            for g in &s.globs {
                for t in self.walk(at, g, seen) {
                    if let Target::Mod(m) = t {
                        v.extend(self.lookup(&m, name, seen));
                    }
                }
            }
        }
        if v.is_empty() && self.crates.contains_key(name) {
            v.push(Target::Mod(vec![name.into()]));
        }
        v
    }
    fn walk(&self, at: &[String], path: &[String], seen: &mut HashSet<(Mod, String)>) -> Vec<Target> {
        let Some((first, rest)) = path.split_first() else { return vec![Target::Mod(at.to_vec())] };
        let mut now = match first.as_str() {
            "crate" => vec![Target::Mod(at[..1].to_vec())],
            "self" => vec![Target::Mod(at.to_vec())],
            "super" => vec![Target::Mod(at[..at.len().max(2) - 1].to_vec())],
            // `use image::image`: the name being looked up may also be a crate
            n => {
                let v = self.lookup(at, n, seen);
                if v.is_empty() && self.crates.contains_key(n) { vec![Target::Mod(vec![n.into()])] } else { v }
            }
        };
        for n in rest {
            let mut next = Vec::new();
            for t in now {
                if let Target::Mod(m) = t {
                    match n.as_str() {
                        "super" => next.push(Target::Mod(m[..m.len().max(2) - 1].to_vec())),
                        "self" => next.push(Target::Mod(m)),
                        n => next.extend(self.lookup(&m, n, seen)),
                    }
                }
            }
            now = next;
        }
        now
    }

    /// The item that a path names
    pub fn item(&self, at: &Mod, path: &[String], fits: impl Fn(&What) -> bool) -> Option<Id> {
        let k = (at.clone(), path.to_vec());
        if let Some(v) = self.found.borrow().get(&k) {
            return v.iter().find(|i| fits(&self.items[**i].what)).copied();
        }
        let v: Vec<Id> = self.walk(at, path, &mut HashSet::new()).into_iter().filter_map(|t| if let Target::Item(i) = t { Some(i) } else { None }).collect();
        let r = v.iter().find(|i| fits(&self.items[**i].what)).copied();
        self.found.borrow_mut().insert(k, v);
        r
    }

    /// Whether a path means `name` of the crate `krate`, which is not read here: written out, or brought in by `use`
    pub fn outside(&self, at: &Mod, path: &[String], krate: &str, name: &str) -> bool {
        let whole = |v: &[String]| v.len() >= 2 && v[0] == krate && v[v.len() - 1] == name;
        let Some((first, rest)) = path.split_first() else { return false };
        whole(path) || self.scopes.get(at).is_some_and(|s| {
            s.uses.get(first).is_some_and(|u| whole(&[u.as_slice(), rest].concat())) || path.len() == 1 && first == name && s.globs.iter().any(|g| g.len() == 1 && g[0] == krate)
        })
    }

    /// `crate/path/file.rs:12`
    pub fn place(&self, root: &Path, id: Id) -> String {
        let i = &self.items[id];
        format!("{}:{}", self.files[i.file].path.strip_prefix(root).unwrap_or(&self.files[i.file].path).display(), i.lines.0)
    }
}
