//! Files, paths and time. A path is a string in Kinyras, a duration and a moment are seconds in `f64`, an error of the system is its text.
//! What uses the outside becomes an `act`: `Program` finds those, since calling one makes an act too.
use crate::translate::{Tx, X, listed};
use crate::types::Ty;
use proc_macro2::Span;
use syn::spanned::Spanned;

fn res(t: Ty) -> Ty {
    Ty::Res(Box::new(t), Box::new(Ty::Str))
}
fn opt(t: Ty) -> Ty {
    Ty::Opt(Box::new(t))
}
fn bytes() -> Ty {
    Ty::List(Box::new(Ty::Int("u8")))
}

impl Tx<'_> {
    /// `fs::write(..)`, `Instant::now()` and others. `None`: not one that is known here
    pub fn files_call(&mut self, ty: &str, last: &str, c: &syn::ExprCall) -> Option<X> {
        let s = c.span();
        let seconds = |t: &mut Self, by: &str| {
            let x = t.e(&c.args[0], None);
            let v = match x.t {
                Ty::F64 => x.at(8),
                _ => format!("f64({})", x.s),
            };
            X { s: if by.is_empty() { v } else { format!("{v} / {by}") }, t: Ty::F64, p: if by.is_empty() { 8 } else { 7 } }
        };
        Some(match (ty, last, c.args.len()) {
            ("Path", "new", 1) | ("PathBuf", "from", 1) => {
                let x = self.e(&c.args[0], None);
                if matches!(x.t, Ty::Str | Ty::Path) || x.t == Ty::Unknown && !self.last { X { t: Ty::Path, ..x } } else { self.own("a path of this", s) }
            }
            ("PathBuf", "new", 0) => X::new("\"\"", Ty::Path),
            ("fs", "write", 2) => {
                let p = self.path_text(&c.args[0], s);
                let x = self.e(&c.args[1], None);
                match x.t {
                    Ty::Str => X::new(format!("write_text({p}, {})", listed(self, x)), res(Ty::Unit)),
                    Ty::List(_) | Ty::Arr(..) => {
                        let v = if matches!(x.t, Ty::Arr(..)) { format!("{}[..]", x.at(9)) } else { listed(self, x) };
                        X::new(format!("write_bytes({p}, {v})"), res(Ty::Unit))
                    }
                    _ if !self.last => X::new("?", res(Ty::Unit)),
                    _ => self.own("writing of this", s),
                }
            }
            ("fs", "rename" | "copy", 2) => {
                let (a, b) = (self.path_text(&c.args[0], s), self.path_text(&c.args[1], s));
                X::new(format!("{}({a}, {b})", if last == "copy" { "copy_file" } else { "move_file" }), res(Ty::Unit))
            }
            ("fs", "read_to_string" | "read" | "create_dir_all", 1) => {
                let p = self.path_text(&c.args[0], s);
                match last {
                    "read" => X::new(format!("read_bytes({p})"), res(bytes())),
                    "create_dir_all" => X::new(format!("make_folder({p})"), res(Ty::Unit)),
                    _ => X::new(format!("read_text({p})"), res(Ty::Str)),
                }
            }
            // to Rust a file that is not there is an error
            ("fs", "remove_file" | "remove_dir_all", 1) => {
                let p = self.path_text(&c.args[0], s);
                let (at, k, e) = (self.new_name(), self.new_name(), self.new_name());
                let f = if last == "remove_file" { last } else { "remove_folder" };
                X::new(format!("{{ let {at} = {p}; let {k}: ()! = match {f}({at}) {{ Ok(true) => Ok(()), Ok(false) => Err(format!(\"{{}}: no such file or folder\", {at})), Err({e}) => Err({e}) }}; {k} }}"), res(Ty::Unit))
            }
            ("Instant", "now", 0) => X::new("clock()", Ty::F64),
            ("Duration", "from_secs" | "from_secs_f64" | "from_secs_f32", 1) => seconds(self, ""),
            ("Duration", "from_millis", 1) => seconds(self, "1000.0"),
            ("Duration", "from_micros", 1) => seconds(self, "1000000.0"),
            ("Duration", "from_nanos", 1) => seconds(self, "1000000000.0"),
            ("thread", "sleep", 1) => {
                let x = self.e(&c.args[0], None);
                if x.t != Ty::F64 && self.last { self.own("a sleep of this", s) } else { X::new(format!("sleep({})", x.s), Ty::Unit) }
            }
            ("process", "id", 0) => X::new("u32(process_id())", Ty::Int("u32")),
            ("env", "temp_dir", 0) => X::new("temp_folder()", Ty::Path),
            ("env", "var_os", 1) => X::new(format!("env_var({})", self.path_text(&c.args[0], s)), opt(Ty::Str)),
            ("env", "var", 1) => X::new(format!("env_var({}).ok_or(\"environment variable not found\")", self.path_text(&c.args[0], s)), res(Ty::Str)),
            _ => return None,
        })
    }
    fn path_text(&mut self, e: &syn::Expr, s: Span) -> String {
        let x = self.e(e, None);
        if !matches!(x.t, Ty::Str | Ty::Path) && self.last {
            return self.own("a path of this", s).s;
        }
        listed(self, x)
    }

    /// `SystemTime::now().duration_since(UNIX_EPOCH)`
    pub fn since_1970(&mut self, m: &syn::ExprMethodCall) -> Option<X> {
        let syn::Expr::Call(c) = &*m.receiver else { return None };
        let (syn::Expr::Path(f), Some(syn::Expr::Path(from))) = (&*c.func, m.args.first()) else { return None };
        let f = crate::types::segments(&f.path);
        (m.method == "duration_since" && f.ends_with(&["SystemTime".into(), "now".into()]) && from.path.segments.last()?.ident == "UNIX_EPOCH")
            .then(|| {
                let k = self.new_name();
                X::new(format!("{{ let {k}: f64! = Ok(f64(unix_nanos()) / 1000000000.0); {k} }}"), res(Ty::F64))
            })
    }
    /// Of a moment or a duration, which are the only `f64` that have these
    pub fn time_method(&mut self, m: &syn::ExprMethodCall, a: &X, n: &str) -> Option<X> {
        let whole = |by: &str| X::new(format!("int({}{by})", a.at(7)), Ty::Int("u64"));
        Some(match (n, m.args.len()) {
            ("elapsed", 0) => X { s: format!("clock() - {}", a.at(7)), t: Ty::F64, p: 6 },
            ("duration_since", 1) => {
                let b = self.e(&m.args[0], Some(&Ty::F64));
                X { s: format!("{} - {}", a.at(6), b.at(7)), t: Ty::F64, p: 6 }
            }
            ("as_secs_f64", 0) => a.clone(),
            ("as_secs_f32", 0) => X::new(format!("f32({})", a.s), Ty::F32),
            ("as_secs", 0) => whole(""),
            ("as_millis", 0) => whole(" * 1000.0"),
            ("as_micros", 0) => whole(" * 1000000.0"),
            ("as_nanos", 0) => whole(" * 1000000000.0"),
            _ => return None,
        })
    }
    /// Of a path
    pub fn path_method(&mut self, m: &syn::ExprMethodCall, a: &X, n: &str) -> Option<X> {
        let s = m.span();
        let part = |t: &mut Self, f: &str, ask: &str| {
            let given = if f == "path_folder" { Ty::Path } else { Ty::Str };
            let k = t.new_name();
            X::new(format!("{{ let {k} = {}; if is_empty({ask}({k})) {{ None }} else {{ Some({f}({k})) }} }}", a.s), opt(given))
        };
        Some(match (n, m.args.len()) {
            ("to_path_buf" | "as_path", 0) => a.clone(),
            ("display" | "into_owned" | "to_string_lossy" | "as_os_str" | "into_os_string", 0) => X { t: Ty::Str, ..a.clone() },
            ("to_str", 0) => X::new(format!("Some({})", a.s), opt(Ty::Str)),
            ("join", 1) => X::new(format!("path_join({}, {})", a.s, self.path_text(&m.args[0], s)), Ty::Path),
            ("with_file_name", 1) => {
                let b = self.path_text(&m.args[0], s);
                X::new(format!("path_join(path_folder({}), {b})", a.s), Ty::Path)
            }
            ("with_extension", 1) => {
                let (b, k, e) = (self.path_text(&m.args[0], s), self.new_name(), self.new_name());
                X::new(format!("{{ let {k} = {}; let {e} = {b}; path_join(path_folder({k}), if is_empty({e}) {{ path_stem({k}) }} else {{ path_stem({k}) + \".\" + {e} }}) }}", a.s), Ty::Path)
            }
            ("is_file", 0) => X::new(format!("is_file({})", a.s), Ty::Bool),
            ("is_dir", 0) => X::new(format!("is_folder({})", a.s), Ty::Bool),
            ("exists", 0) => {
                let k = self.new_name();
                X::new(format!("{{ let {k} = {}; is_file({k}) || is_folder({k}) }}", a.s), Ty::Bool)
            }
            ("parent", 0) => part(self, "path_folder", "path_name"),
            ("file_name", 0) => part(self, "path_name", "path_name"),
            ("file_stem", 0) => part(self, "path_stem", "path_stem"),
            ("extension", 0) => part(self, "path_ending", "path_ending"),
            _ => return None,
        })
    }
}
