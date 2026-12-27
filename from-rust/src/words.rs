//! Strings, maps, sets and results.
use crate::translate::{ATOM, Tx, X, listed};
use crate::types::Ty;
use proc_macro2::Span;
use std::collections::HashMap;
use syn::spanned::Spanned;

fn plain(s: &str) -> bool {
    s.chars().all(|c| c.is_alphanumeric() || "_.\u{1}\u{2}".contains(c)) || s.starts_with('"') && s.ends_with('"') && s.matches('"').count() == 2
}
fn bare(e: &syn::Expr) -> &syn::Expr {
    match e {
        syn::Expr::Paren(p) => bare(&p.expr),
        syn::Expr::Reference(p) => bare(&p.expr),
        syn::Expr::Unary(syn::ExprUnary { op: syn::UnOp::Deref(_), expr, .. }) => bare(expr),
        e => e,
    }
}

impl Tx<'_> {
    /// A name for a value that is written more than once, made on a line of its own before
    fn once(&mut self, x: X, s: Span) -> X {
        if plain(&x.s) {
            return x;
        }
        let k = self.new_name();
        let text = listed(self, x.clone());
        match &mut self.pre {
            Some(p) => p.push(format!("let {k} = {text};")),
            None => return self.own("a place found by a computed key inside an expression", s),
        }
        X::new(k, x.t)
    }
    /// `m.entry(k).or_insert(v)`, `m.get_mut(&k).unwrap()`, `xs.last_mut().unwrap()`: the place itself
    pub fn place_of(&mut self, e: &syn::Expr) -> Option<X> {
        let syn::Expr::MethodCall(m) = bare(e) else { return None };
        let n = m.method.to_string();
        let syn::Expr::MethodCall(from) = bare(&m.receiver) else { return None };
        let s = m.span();
        match n.as_str() {
            "or_insert" | "or_default" | "or_insert_with" if from.method == "entry" => {
                let map = self.e(&from.receiver, None);
                let (kt, vt) = if let Ty::Map(k, v) = &map.t { ((**k).clone(), (**v).clone()) } else { (Ty::Unknown, Ty::Unknown) };
                let k = self.e(&from.args[0], Some(&kt).filter(|t| t.known()));
                let v = match n.as_str() {
                    "or_insert" => self.e(&m.args[0], Some(&vt).filter(|t| t.known())),
                    "or_default" if vt == Ty::Unknown => X::new("?", Ty::Unknown),
                    "or_default" => self.default(&vt, s),
                    _ => {
                        let mut pre = Vec::new();
                        self.scope.push(HashMap::new());
                        let x = self.apply(&mut pre, &m.args[0], Vec::new(), Some(&vt).filter(|t| t.known()));
                        self.scope.pop();
                        if pre.is_empty() { x } else { X::new(format!("{{\n{}\n{}\n}}", pre.join("\n"), x.s), x.t) }
                    }
                };
                self.learn(&from.receiver, &Ty::Map(Box::new(k.t.clone()), Box::new(v.t.clone())));
                if !matches!(map.t, Ty::Map(..)) {
                    return Some(if self.last { self.own("entry of this", s) } else { X::new("?", v.t) });
                }
                let k = self.once(k, s);
                if self.pre.is_none() {
                    return Some(self.own("entry inside an expression", s));
                }
                let v = X { t: if vt.known() { vt } else { v.t }, s: v.s, p: v.p };
                let text = if let (Some((w, _)), true) = (v.t.narrow(), v.s.chars().all(|c| c.is_ascii_digit())) { format!("{w}({})", v.s) } else { v.s };
                // what is computed only where nothing is there yet may change something
                let line = if n == "or_insert_with" && text.contains('(') {
                    format!("if !contains({0}, {1}) {{ insert(&mut {0}, {1}, {text}); }}", map.s, k.s)
                } else {
                    format!("or_insert(&mut {}, {}, {text});", map.s, k.s)
                };
                self.pre.as_mut().unwrap().push(line);
                Some(X::new(format!("{}[{}]", map.at(ATOM), k.s), v.t))
            }
            "unwrap" | "expect" => self.lent(&syn::Expr::MethodCall(from.clone())).map(|x| x.1),
            _ => None,
        }
    }
    /// `m.get_mut(&k)` and its like: whether it is there, and the place
    pub fn lent(&mut self, e: &syn::Expr) -> Option<(String, X)> {
        let syn::Expr::MethodCall(m) = bare(e) else { return None };
        let n = m.method.to_string();
        if let (true, syn::Expr::MethodCall(r)) = (n == "find", &*m.receiver) {
            if r.method != "iter_mut" {
                return None;
            }
            // which one it is, first
            let (xs, f, k) = (&r.receiver, &m.args[0], self.new_name());
            let i = self.e(&syn::parse_quote!(#xs.iter().position(#f)), None).s;
            let a = self.e(xs, None);
            let t = a.t.item().cloned().unwrap_or(Ty::Unknown);
            match &mut self.pre {
                Some(p) => p.push(format!("let {k} = {i};")),
                None => return None,
            }
            return Some((format!("is_some({k})"), X::new(format!("{}[unwrap({k})]", a.at(ATOM)), t)));
        }
        if !["get_mut", "last_mut", "first_mut"].contains(&n.as_str()) || m.args.len() != usize::from(n == "get_mut") || matches!(m.args.first(), Some(syn::Expr::Range(_))) {
            return None;
        }
        let a = self.e(&m.receiver, None);
        match a.t.clone() {
            Ty::Map(k, v) if n == "get_mut" => {
                let x = self.e(&m.args[0], Some(&k));
                let x = self.once(x, m.span());
                Some((format!("contains({}, {})", a.s, x.s), X::new(format!("{}[{}]", a.at(ATOM), x.s), *v)))
            }
            Ty::List(t) if a.s.chars().all(|c| c.is_alphanumeric() || "_.[]\u{1}\u{2}".contains(c)) => {
                let k = match n.as_str() {
                    "get_mut" => {
                        let x = self.e(&m.args[0], None);
                        self.once(x, m.span()).s
                    }
                    "first_mut" => "0".into(),
                    _ => format!("len({}) - 1", a.s),
                };
                let there = if n == "get_mut" { format!("{k} < len({})", a.s) } else { format!("!is_empty({})", a.s) };
                Some((there, X::new(format!("{}[{k}]", a.s), *t)))
            }
            _ => None,
        }
    }

    /// What `split`, `starts_with` and others look for
    pub fn pattern_text(&mut self, e: &syn::Expr) -> Option<String> {
        if !matches!(bare(e), syn::Expr::Closure(_) | syn::Expr::Array(_)) && !matches!(bare(e), syn::Expr::Path(p) if p.path.segments.len() > 1) {
            let x = self.e(e, None);
            if matches!(x.t, Ty::Str | Ty::Char) || !self.last && x.t == Ty::Unknown {
                return Some(x.s);
            }
        }
        self.own("looking for something in a string that is not a string", e.span());
        None
    }
    pub fn str_method(&mut self, m: &syn::ExprMethodCall, a: X, n: &str, want: Option<&Ty>) -> X {
        let s = m.span();
        let text = |f: &str, v: &[&str], t: Ty| X::new(format!("{f}({}{})", a.s, v.iter().map(|x| format!(", {x}")).collect::<String>()), t);
        let same = a.t.clone();
        match (n, m.args.len()) {
            ("len" | "len_utf8", 0) => text("len", &[], Ty::Int("usize")),
            ("is_empty", 0) => text("is_empty", &[], Ty::Bool),
            ("trim" | "trim_start" | "trim_end" | "to_uppercase" | "to_lowercase", 0) if same == Ty::Str => text(n, &[], Ty::Str),
            ("to_ascii_lowercase" | "to_ascii_uppercase", 0) => text(n, &[], same),
            ("is_alphabetic" | "is_numeric" | "is_alphanumeric" | "is_whitespace" | "is_uppercase" | "is_lowercase" | "is_ascii_alphabetic" | "is_ascii_alphanumeric" | "is_ascii_digit" | "is_ascii_hexdigit" | "is_ascii_uppercase" | "is_ascii_lowercase" | "is_ascii_punctuation", 0) if same == Ty::Char => text(n, &[], Ty::Bool),
            ("is_ascii", 0) if same == Ty::Char => X { s: format!("code({}) < 128", a.s), t: Ty::Bool, p: 5 },
            ("is_ascii", 0) => {
                let k = self.new_name();
                X::new(format!("all(for {k} in bytes({}) {{ {k} < 128 }})", a.s), Ty::Bool)
            }
            ("as_bytes" | "into_bytes", 0) => text("bytes", &[], Ty::List(Box::new(Ty::Int("u8")))),
            ("starts_with" | "ends_with" | "contains", 1) => self.pattern_text(&m.args[0]).map_or(X::new("?", Ty::Bool), |p| text(n, &[&p], Ty::Bool)),
            ("find" | "rfind", 1) => self.pattern_text(&m.args[0]).map_or(X::new("?", Ty::Opt(Box::new(Ty::Int("usize")))), |p| text(n, &[&p], Ty::Opt(Box::new(Ty::Int("usize"))))),
            ("split_once" | "rsplit_once", 1) => self.pattern_text(&m.args[0]).map_or(X::new("?", Ty::Unknown), |p| text(n, &[&p], Ty::Opt(Box::new(Ty::Tuple(vec![Ty::Str, Ty::Str]))))),
            ("strip_prefix" | "strip_suffix", 1) => self.pattern_text(&m.args[0]).map_or(X::new("?", Ty::Opt(Box::new(Ty::Str))), |p| text(n, &[&p], Ty::Opt(Box::new(Ty::Str)))),
            ("trim_start_matches" | "trim_end_matches", 1) => {
                let Some(p) = self.pattern_text(&m.args[0]) else { return X::new("?", Ty::Str) };
                let (k, q) = (self.new_name(), self.new_name());
                let (ask, cut) = if n.contains("start") { ("starts_with", format!("{k}[len({q})..]")) } else { ("ends_with", format!("{k}[..len({k}) - len({q})]")) };
                X::new(format!("{{ var {k} = {}; let {q} = {p}; while !is_empty({q}) && {ask}({k}, {q}) {{ {k} = {cut}; }} {k} }}", a.s), Ty::Str)
            }
            ("replace", 2) => match (self.pattern_text(&m.args[0]), self.pattern_text(&m.args[1])) {
                (Some(p), Some(q)) => text(n, &[&p, &q], Ty::Str),
                _ => X::new("?", Ty::Str),
            },
            ("repeat", 1) => {
                let k = self.e(&m.args[0], None).s;
                text(n, &[&k], Ty::Str)
            }
            ("eq_ignore_ascii_case", 1) => {
                let b = self.e(&m.args[0], None).s;
                X { s: format!("to_ascii_lowercase({}) == to_ascii_lowercase({b})", a.s), t: Ty::Bool, p: 5 }
            }
            ("push_str" | "push", 1) => {
                let p = self.arg(&m.receiver, &Ty::Str, true);
                let x = self.e(&m.args[0], None).s;
                X::new(format!("push({p}, {x})"), Ty::Unit)
            }
            ("clear", 0) => {
                let p = self.arg(&m.receiver, &Ty::Str, true);
                X::new(format!("clear({p})"), Ty::Unit)
            }
            ("reserve", 1) => X::new("", Ty::Unit),
            ("parse", 0) => {
                let t = m.turbofish.as_ref().and_then(|t| t.args.first()).and_then(|a| if let syn::GenericArgument::Type(t) = a { Some(self.ts.ty(&self.at, self.me.as_ref(), t)) } else { None });
                let t = t.filter(|t| *t != Ty::Unknown).or_else(|| if let Some(Ty::Res(t, _)) = want { Some((**t).clone()).filter(|t| *t != Ty::Unknown) } else { None });
                match t {
                    None if !self.last => X::new("?", Ty::Res(Box::new(Ty::Unknown), Box::new(Ty::Str))),
                    Some(t) => self.parsed(a, t, s),
                    None => self.own("parse without its type", s),
                }
            }
            _ => self.own(format!("{n} of a string"), s),
        }
    }
    /// `s.parse::<t>()`
    pub fn parsed(&mut self, a: X, t: Ty, s: Span) -> X {
        let r = Ty::Res(Box::new(t.clone()), Box::new(Ty::Str));
        if !(t.float() || t.int() || t == Ty::Bool) {
            return if t == Ty::Unknown && !self.last { X::new("?", r) } else { self.own("parse of this type", s) };
        }
        let (k, q, say) = (self.new_name(), self.new_name(), self.say(&r));
        // a usize has no sign, an int has
        if t.unsigned() && t.narrow().is_none() {
            return X::new(format!("{{ let {q} = {}; let {k}: {say} = if starts_with({q}, \"-\") {{ Err(\"invalid digit found in string\") }} else {{ parse({q}) }}; {k} }}", a.s), r);
        }
        X::new(format!("{{ let {k}: {say} = parse({}); {k} }}", a.s), r)
    }

    /// The alternative of `Json` that `Value::Array` and its like are
    pub fn json_kind(&self, p: &syn::Path) -> Option<&'static str> {
        let v = crate::types::segments(p);
        let (last, of) = v.split_last()?;
        if !self.ts.w.outside(&self.at, of, "serde_json", "Value") {
            return None;
        }
        Some(match last.as_str() {
            "Null" => "Null",
            "Bool" => "Bool",
            "Number" => "Num",
            "String" => "Str",
            "Array" => "List",
            "Object" => "Map",
            _ => return None,
        })
    }
    /// `Value::String(x)` and `Value::from(x)`
    pub fn json_made(&mut self, p: &syn::Path, x: &syn::Expr, s: Span) -> X {
        let kind = self.json_kind(p);
        let want = match kind {
            Some("List") => Some(Ty::List(Box::new(Ty::Json))),
            Some("Map") => Some(Ty::Map(Box::new(Ty::Str), Box::new(Ty::Json))),
            Some("Num") => return self.own("a number of JSON on its own", s),
            _ => None,
        };
        let x = self.e(x, want.as_ref());
        if !self.ts.holds(&x.t) {
            return if self.last { self.gap("serde", s) } else { X::new("?", Ty::Json) };
        }
        let x = listed(self, x);
        X::new(kind.map_or(format!("to_json({x})"), |k| format!("Json::{k}({x})")), Ty::Json)
    }
    /// `json!(..)`
    pub fn json_text(&mut self, m: &syn::Macro) -> X {
        X::new(format!("json!({})", self.json_part(m.tokens.clone(), m.span())), Ty::Json)
    }
    fn json_part(&mut self, t: proc_macro2::TokenStream, s: Span) -> String {
        use proc_macro2::{Delimiter, TokenTree as T};
        let v: Vec<T> = t.clone().into_iter().collect();
        let split = |g: &proc_macro2::Group| -> Vec<Vec<T>> {
            let all: Vec<T> = g.stream().into_iter().collect();
            all.split(|t| matches!(t, T::Punct(p) if p.as_char() == ',')).filter(|v| !v.is_empty()).map(<[T]>::to_vec).collect()
        };
        match &v[..] {
            [T::Ident(i)] if i == "null" => return "null".into(),
            [T::Group(g)] if g.delimiter() == Delimiter::Bracket => {
                return format!("[{}]", split(g).into_iter().map(|p| self.json_part(p.into_iter().collect(), s)).collect::<Vec<_>>().join(", "));
            }
            [T::Group(g)] if g.delimiter() == Delimiter::Brace => {
                let mut o = Vec::new();
                for p in split(g) {
                    match &p[..] {
                        [T::Literal(k), T::Punct(c), rest @ ..] if c.as_char() == ':' && !rest.is_empty() => o.push(format!("{k}: {}", self.json_part(rest.iter().cloned().collect(), s))),
                        _ => return self.own("json! with a key that is computed", s).s,
                    }
                }
                return if o.is_empty() { "{}".into() } else { format!("{{ {} }}", o.join(", ")) };
            }
            _ => {}
        }
        let Ok(e) = syn::parse2::<syn::Expr>(t) else { return self.own("this json!", s).s };
        let x = self.e(&e, None);
        if !self.ts.holds(&x.t) {
            if x.t.known() || self.last {
                return self.own("json! of a value that is not data", s).s;
            }
            return "?".into();
        }
        // a list or a block in it would be read as JSON
        if x.s.starts_with(['[', '{']) { format!("({})", listed(self, x)) } else { listed(self, x) }
    }
    pub fn json_method(&mut self, m: &syn::ExprMethodCall, a: X, n: &str) -> X {
        let s = m.span();
        // what is lent needs a name to lend from
        if !plain(&a.s) && matches!(n, "as_str" | "as_array" | "as_object" | "get") {
            let k = self.new_name();
            let r = self.json_method(m, X::new(k.clone(), Ty::Json), n);
            return X::new(format!("{{ let {k}: Json = {}; {} }}", a.s, r.s), r.t);
        }
        let copy = |t: &mut Self, f: String, ty: Ty| {
            let k = t.new_name();
            X::new(format!("match {f} {{ Some({k}) => Some(clone({k})), None => None }}"), Ty::Opt(Box::new(ty)))
        };
        let map = Ty::Map(Box::new(Ty::Str), Box::new(Ty::Json));
        match (n, m.args.len()) {
            ("is_null" | "is_string" | "is_number" | "is_array" | "is_object", 0) => X::new(format!("{n}({})", a.s), Ty::Bool),
            ("is_boolean", 0) => X::new(format!("matches!({}, Json::Bool(_))", a.s), Ty::Bool),
            ("as_bool", 0) => X::new(format!("as_bool({})", a.s), Ty::Opt(Box::new(Ty::Bool))),
            ("as_i64", 0) => X::new(format!("as_int({})", a.s), Ty::Opt(Box::new(Ty::Int("i64")))),
            ("as_u64", 0) => X::new(format!("as_u64({})", a.s), Ty::Opt(Box::new(Ty::Int("u64")))),
            ("as_f64", 0) => X::new(format!("as_f64({})", a.s), Ty::Opt(Box::new(Ty::F64))),
            ("as_str", 0) => copy(self, format!("as_str({})", a.s), Ty::Str),
            ("as_array", 0) => copy(self, format!("as_array({})", a.s), Ty::List(Box::new(Ty::Json))),
            ("as_object", 0) => copy(self, format!("as_object({})", a.s), map),
            ("get", 1) => {
                let x = self.e(&m.args[0], None);
                match x.t {
                    Ty::Str => copy(self, format!("json_key({}, {})", a.s, x.s), Ty::Json),
                    Ty::Int(_) => copy(self, format!("json_item({}, {})", a.s, x.s), Ty::Json),
                    _ if !self.last => X::new("?", Ty::Opt(Box::new(Ty::Json))),
                    _ => self.own("get of this from JSON", s),
                }
            }
            ("to_string", 0) => X::new(format!("write_json({})", a.s), Ty::Str),
            ("get_mut" | "as_object_mut" | "as_array_mut" | "take" | "pointer_mut", _) => self.gap("places kept in a value (&mut)", s),
            _ => self.own(format!("{n} of JSON"), s),
        }
    }

    pub fn map_method(&mut self, m: &syn::ExprMethodCall, a: X, n: &str) -> X {
        let s = m.span();
        let (k, v) = match a.t.clone() {
            Ty::Map(k, v) => (*k, Some(*v)),
            Ty::Set(k) => (*k, None),
            _ => unreachable!(),
        };
        let known = |t: &Ty| Some(t.clone()).filter(|t| t.known());
        match (n, m.args.len()) {
            ("len", 0) => X::new(format!("len({})", a.s), Ty::Int("usize")),
            ("is_empty", 0) => X::new(format!("is_empty({})", a.s), Ty::Bool),
            ("contains_key" | "contains", 1) => {
                let x = self.e(&m.args[0], known(&k).as_ref());
                X::new(format!("contains({}, {})", a.s, listed(self, x)), Ty::Bool)
            }
            ("get", 1) if v.is_some() => {
                let x = self.e(&m.args[0], known(&k).as_ref());
                X::new(format!("get({}, {})", a.s, listed(self, x)), Ty::Opt(Box::new(v.unwrap())))
            }
            ("insert", _) => {
                let p = self.arg(&m.receiver, &a.t, true);
                let x = self.e(&m.args[0], known(&k).as_ref());
                let mut text = format!("insert({p}, {}", listed(self, x.clone()));
                let Some(v) = v else {
                    self.learn(&m.receiver, &Ty::Set(Box::new(x.t)));
                    return X::new(text + ")", Ty::Bool);
                };
                let y = self.e(&m.args[1], known(&v).as_ref());
                self.learn(&m.receiver, &Ty::Map(Box::new(x.t), Box::new(y.t.clone())));
                text += &format!(", {})", listed(self, X { t: if v.known() { v.clone() } else { y.t.clone() }, ..y.clone() }));
                X::new(text, Ty::Opt(Box::new(if v.known() { v } else { y.t })))
            }
            ("remove", 1) => {
                let p = self.arg(&m.receiver, &a.t, true);
                let x = self.e(&m.args[0], known(&k).as_ref()).s;
                X::new(format!("remove({p}, {x})"), v.map_or(Ty::Bool, |v| Ty::Opt(Box::new(v))))
            }
            ("clear", 0) => {
                let p = self.arg(&m.receiver, &a.t, true);
                X::new(format!("clear({p})"), Ty::Unit)
            }
            ("reserve", 1) => X::new("", Ty::Unit),
            ("extend", 1) => {
                let p = self.arg(&m.receiver, &a.t, true);
                let it = self.source(&m.args[0]);
                let x = self.as_text(it);
                let (i, j) = (self.new_name(), self.new_name());
                let item = if let Ty::Set(t) = &x.t { Some(&**t) } else { x.t.item() };
                match (&v, item, &x.t) {
                    (None, Some(t), _) => {
                        let t = Ty::Set(Box::new(t.clone()));
                        self.learn(&m.receiver, &t);
                        X::new(format!("for {i} in {} {{ insert({p}, {i}); }}", x.s), Ty::Unit)
                    }
                    (Some(_), Some(Ty::Tuple(_)), _) | (Some(_), _, Ty::Map(..)) => X::new(format!("for ({i}, {j}) in {} {{ insert({p}, {i}, {j}); }}", x.s), Ty::Unit),
                    _ => if self.last { self.own("extend of a map by this", s) } else { X::new("?", Ty::Unit) },
                }
            }
            ("retain", 1) => {
                let p = self.arg(&m.receiver, &a.t, true);
                let (i, j) = (self.new_name(), self.new_name());
                let mut pre = Vec::new();
                self.scope.push(HashMap::new());
                let args = [Some(X::new(i.clone(), k)), v.map(|v| X::new(format!("{}[{i}]", a.at(ATOM)), v))].into_iter().flatten().collect::<Vec<_>>();
                let over = if args.len() == 2 { format!("keys({})", a.s) } else { a.s.clone() };
                let c = self.apply(&mut pre, &m.args[0], args, Some(&Ty::Bool));
                self.scope.pop();
                let _ = j;
                X::new(format!("for {i} in {over} {{\n{}\nif !({}) {{ remove({p}, {i}); }}\n}}", pre.join("\n"), c.s), Ty::Unit)
            }
            ("first_key_value" | "last_key_value" | "first" | "last", 0) => {
                let (i, j) = (self.new_name(), self.new_name());
                let t = v.map_or(k.clone(), |v| Ty::Tuple(vec![k, v]));
                let (names, out) = if matches!(t, Ty::Tuple(_)) && matches!(a.t, Ty::Map(..)) { (format!("({i}, {j})"), format!("({i}, {j})")) } else { (i.clone(), i) };
                if n.starts_with("first") {
                    return X::new(format!("first(for {names} in {} {{ {out} }})", a.s), Ty::Opt(Box::new(t)));
                }
                let l = self.new_name();
                X::new(format!("{{ let {l} = [for {names} in {} {{ {out} }}]; if is_empty({l}) {{ None }} else {{ Some(last({l})) }} }}", a.s), Ty::Opt(Box::new(t)))
            }
            ("entry" | "get_mut", _) => self.gap("places kept in a value (&mut)", s),
            _ => self.own(format!("{n} of a map or a set"), s),
        }
    }

    /// `|e| ..` of `map_err` and others: the text of the closure, and what it gives
    fn small(&mut self, f: &syn::Expr, args: &[Ty], want: Option<&Ty>) -> (String, Ty) {
        let mut pre = Vec::new();
        self.scope.push(HashMap::new());
        let names: Vec<String> = args.iter().map(|_| self.new_name()).collect();
        let x = self.apply(&mut pre, f, names.iter().zip(args).map(|(n, t)| X::new(n.clone(), t.clone())).collect(), want);
        self.scope.pop();
        let l = listed(self, x.clone());
        (format!("|{}| {}", names.join(", "), if pre.is_empty() { l } else { format!("{{\n{}\n{l}\n}}", pre.join("\n")) }), x.t)
    }
    pub fn res_method(&mut self, m: &syn::ExprMethodCall, a: X, n: &str, want: Option<&Ty>) -> X {
        let s = m.span();
        let Ty::Res(t, e) = a.t.clone() else { unreachable!() };
        let res = |t: Ty, e: Ty| Ty::Res(Box::new(t), Box::new(e));
        // the answer or the reason in names of their own, and the whole in a name that says its type
        let turned = |f: &mut Self, ok: &str, err: &str, k: &str, to: Ty| {
            if !to.known() {
                return if f.last { f.own("a result whose type is not known", s) } else { X::new("?", to) };
            }
            let (r, say) = (f.new_name(), f.say(&to));
            X::new(format!("{{ let {r}: {say} = match {} {{\nOk({k}) => {ok},\nErr({k}) => {err},\n}}; {r} }}", a.s), to)
        };
        match (n, m.args.len()) {
            ("is_ok" | "is_err", 0) => X::new(format!("{n}({})", a.s), Ty::Bool),
            ("ok", 0) => X::new(format!("ok({})", a.s), Ty::Opt(t)),
            ("err", 0) => {
                let k = self.new_name();
                X::new(format!("match {} {{ Err({k}) => Some({k}), Ok(_) => None }}", a.s), Ty::Opt(e))
            }
            ("unwrap" | "expect", _) => X::new(format!("unwrap({})", a.s), *t),
            ("map_err", 1) => {
                let w = if let Some(Ty::Res(_, w)) = want { Some((**w).clone()) } else { None };
                let (f, to) = self.small(&m.args[0], &[*e], w.as_ref().filter(|t| t.known()));
                X::new(format!("map_err({}, {f})", a.s), res(*t, to))
            }
            // of a chain of reasons only the last one is shown by to_string
            ("context", 1) => {
                let x = self.e(&m.args[0], Some(&Ty::Str)).s;
                X::new(format!("map_err({}, |_| {x})", a.s), res(*t, Ty::Str))
            }
            ("with_context", 1) => {
                let (f, _) = self.small(&m.args[0], &[], Some(&Ty::Str));
                X::new(format!("map_err({}, |_| {})", a.s, f.trim_start_matches("|| ")), res(*t, Ty::Str))
            }
            ("unwrap_or", 1) => {
                let x = self.e(&m.args[0], Some(&t));
                X { s: format!("ok({}) ?? {}", a.s, x.at(3)), t: *t, p: 2 }
            }
            ("unwrap_or_default", 0) => match self.zero(&t) {
                Some(z) => X { s: format!("ok({}) ?? {z}", a.s), t: *t, p: 2 },
                None => self.own("a default of this type", s),
            },
            ("unwrap_or_else", 1) => {
                let (k, mut pre) = (self.new_name(), Vec::new());
                self.scope.push(HashMap::new());
                let x = self.apply(&mut pre, &m.args[0], vec![X::new(k.clone(), *e)], Some(&t));
                self.scope.pop();
                X::new(format!("match {} {{\nOk({k}) => {k},\nErr({k}) => {{\n{}\n{}\n}}\n}}", a.s, pre.join("\n"), x.s), *t)
            }
            ("map" | "and_then", 1) => {
                let k = self.new_name();
                let w = if let Some(Ty::Res(w, _)) = want { Some((**w).clone()) } else { None }.filter(Ty::known);
                let mut pre = Vec::new();
                self.scope.push(HashMap::new());
                let x = self.apply(&mut pre, &m.args[0], vec![X::new(k.clone(), *t)], if n == "map" { w.as_ref() } else { want });
                self.scope.pop();
                let l = if x.t == Ty::Unit {
                    if !x.s.is_empty() {
                        pre.push(format!("{};", x.s.trim_end_matches(';')));
                    }
                    "()".into()
                } else {
                    listed(self, x.clone())
                };
                let (to, l) = if n == "map" { (res(x.t, (*e).clone()), format!("Ok({l})")) } else {
                    let mut to = x.t;
                    to.learn(&res(Ty::Unknown, (*e).clone()));
                    (to, l)
                };
                let ok = if pre.is_empty() { l } else { format!("{{\n{}\n{l}\n}}", pre.join("\n")) };
                turned(self, &ok, &format!("Err({k})"), &k, to)
            }
            ("is_ok_and" | "is_err_and", 1) => {
                let (k, mut pre) = (self.new_name(), Vec::new());
                self.scope.push(HashMap::new());
                let x = self.apply(&mut pre, &m.args[0], vec![X::new(k.clone(), if n == "is_ok_and" { *t } else { *e })], Some(&Ty::Bool));
                self.scope.pop();
                let (yes, no) = if n == "is_ok_and" { ("Ok", "Err") } else { ("Err", "Ok") };
                X::new(format!("match {} {{\n{yes}({k}) => {{\n{}\n{}\n}}\n{no}(_) => false,\n}}", a.s, pre.join("\n"), x.s), Ty::Bool)
            }
            _ => self.own(format!("{n} of a result"), s),
        }
    }
    pub fn ok_or(&mut self, m: &syn::ExprMethodCall, a: X, n: &str, i: Ty, want: Option<&Ty>) -> X {
        let w = if let Some(Ty::Res(_, w)) = want { Some((**w).clone()) } else { None }.filter(Ty::known);
        let (f, e) = match n {
            "ok_or" => {
                let x = self.e(&m.args[0], w.as_ref());
                (listed(self, x.clone()), x.t)
            }
            "context" => (self.e(&m.args[0], Some(&Ty::Str)).s, Ty::Str),
            _ => self.small(&m.args[0], &[], w.as_ref()),
        };
        let word = if matches!(n, "ok_or" | "context") { "ok_or" } else { "ok_or_else" };
        X::new(format!("{word}({}, {f})", a.s), Ty::Res(Box::new(i), Box::new(if n.contains("context") { Ty::Str } else { e })))
    }

    /// `format!(..)` and what is written like it. `v` starts with the text
    pub fn written(&mut self, tokens: proc_macro2::TokenStream, s: Span) -> X {
        use syn::parse::Parser;
        let v = match syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated.parse2(tokens) {
            Ok(v) => v.into_iter().collect::<Vec<_>>(),
            Err(_) => return self.own("this format!", s),
        };
        let text = match v.first() {
            Some(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(t), .. })) => t.value(),
            // anyhow!(e)
            Some(e) if v.len() == 1 => {
                let x = self.e(e, None);
                return if matches!(x.t, Ty::Str) || !self.last { X { t: Ty::Str, ..x } } else { self.own("a reason that is not a string", s) };
            }
            _ => return self.own("this format!", s),
        };
        let mut given: Vec<(Option<String>, X)> = Vec::new();
        for e in &v[1..] {
            let (n, e) = match e {
                syn::Expr::Assign(a) => (Some(quote::ToTokens::to_token_stream(&a.left).to_string()), &*a.right),
                e => (None, e),
            };
            let x = self.e(e, None);
            given.push((n, x));
        }
        // the holes: names in them stand for values here
        let b: Vec<char> = text.chars().collect();
        let (mut i, mut next) = (0, 0);
        while i < b.len() {
            if b[i] != '{' || b.get(i + 1) == Some(&'{') {
                i += if b[i] == '{' || b[i] == '}' { 2 } else { 1 };
                continue;
            }
            let end = (i..b.len()).find(|k| b[*k] == '}').unwrap_or(b.len());
            let inside: String = b[i + 1..end].iter().collect();
            i = end + 1;
            let (what, how) = inside.split_once(':').unwrap_or((&inside, ""));
            let what = what.trim();
            let mut names: Vec<&str> = vec![what];
            names.extend(how.split('$').rev().skip(1).map(|p| p.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap()));
            for n in names.iter().filter(|n| n.starts_with(|c: char| c.is_alphabetic() || c == '_')) {
                if !given.iter().any(|g| g.0.as_deref() == Some(n)) {
                    let id = syn::Ident::new(n, s);
                    let x = self.e(&syn::parse_quote!(#id), None);
                    given.push((Some(n.to_string()), x));
                }
            }
            let t = if what.is_empty() {
                next += 1;
                given.get(next - 1)
            } else if let Ok(k) = what.parse::<usize>() {
                given.get(k)
            } else {
                given.iter().find(|g| g.0.as_deref() == Some(what))
            }.map_or(Ty::Unknown, |g| g.1.t.clone());
            let debug = how.ends_with('?');
            if how.contains(".*") {
                self.own("the width .*", s);
            }
            if how.starts_with('#') && !debug && t == Ty::Str {
                self.own("the whole chain of reasons", s);
            }
            match &t {
                Ty::Unknown if !self.last => {}
                Ty::Unknown => _ = self.own("a value in format! whose type is not known", s),
                Ty::No(f) => _ = self.gap(&f.clone(), s),
                t if debug => {
                    let mut shapes = Default::default();
                    self.ts.shapes(t, &mut shapes);
                    if !shapes.is_empty() || has_char(t) {
                        self.own("{:?} of a struct or a char", s);
                    }
                }
                Ty::Shape(_) => _ = self.gap("traits", s),
                Ty::Int(_) | Ty::F32 | Ty::F64 | Ty::Bool | Ty::Str | Ty::Char | Ty::Path => {}
                _ => _ = self.own("this value in format!", s),
            }
        }
        let args: String = given.into_iter().map(|(n, x)| {
            let x = if x.s.contains(['{', '[']) { self.tell(x) } else { x };
            match n {
                Some(n) => format!(", {n} = {}", x.s),
                None => format!(", {}", x.s),
            }
        }).collect();
        if args.is_empty() && !text.contains(['{', '}']) {
            return X::new(format!("{text:?}"), Ty::Str);
        }
        X::new(format!("format!({text:?}{args})"), Ty::Str)
    }

    /// `serde_json::from_str` and its like
    pub fn data_call(&mut self, from: &str, n: &str, c: &syn::ExprCall, want: Option<&Ty>) -> X {
        let s = c.span();
        let res = |t: Ty| Ty::Res(Box::new(t), Box::new(Ty::Str));
        let x = self.e(&c.args[0], None);
        let toml = from == "toml";
        match n {
            "from_str" => {
                let turbo = if let syn::Expr::Path(p) = &*c.func { crate::method::turbo(self, &p.path.segments.last().unwrap().arguments) } else { None };
                let t = turbo.or_else(|| if let Some(Ty::Res(t, _)) = want { Some((**t).clone()) } else { None }).unwrap_or(Ty::Unknown);
                if !t.known() {
                    return if self.last { self.own("data whose type is not known", s) } else { X::new("?", res(t)) };
                }
                if !self.ts.holds(&t) || x.t != Ty::Str {
                    return self.gap("serde", s);
                }
                let (k, say) = (self.new_name(), self.say(&res(t.clone())));
                X::new(format!("{{ let {k}: {say} = {}({}); {k} }}", if toml { "read_toml" } else { "read_json" }, x.s), res(t))
            }
            "to_value" if self.ts.holds(&x.t) && !toml => {
                let k = self.new_name();
                X::new(format!("{{ let {k}: Json! = Ok(to_json({})); {k} }}", x.s), res(Ty::Json))
            }
            "from_value" if x.t == Ty::Json => {
                let turbo = if let syn::Expr::Path(p) = &*c.func { crate::method::turbo(self, &p.path.segments.last().unwrap().arguments) } else { None };
                let t = turbo.or_else(|| if let Some(Ty::Res(t, _)) = want { Some((**t).clone()) } else { None }).unwrap_or(Ty::Unknown);
                if !t.known() {
                    return if self.last { self.own("data whose type is not known", s) } else { X::new("?", res(t)) };
                }
                if !self.ts.holds(&t) {
                    return self.gap("serde", s);
                }
                let (k, say) = (self.new_name(), self.say(&res(t.clone())));
                X::new(format!("{{ let {k}: {say} = from_json({}); {k} }}", x.s), res(t))
            }
            "to_string" | "to_string_pretty" if self.ts.holds(&x.t) && !(toml && n.ends_with("pretty")) => {
                if toml {
                    return X::new(format!("write_toml({})", x.s), res(Ty::Str));
                }
                let k = self.new_name();
                X::new(format!("{{ let {k}: str! = Ok({}({})); {k} }}", if n.ends_with("pretty") { "write_json_pretty" } else { "write_json" }, x.s), res(Ty::Str))
            }
            _ if x.t == Ty::Unknown && !self.last => X::new("?", Ty::Unknown),
            _ => self.gap("serde", s),
        }
    }
}
fn has_char(t: &Ty) -> bool {
    match t {
        Ty::Char => true,
        Ty::List(t) | Ty::Opt(t) | Ty::Arr(t, _) | Ty::Set(t) => has_char(t),
        Ty::Map(a, b) | Ty::Res(a, b) => has_char(a) || has_char(b),
        Ty::Tuple(v) => v.iter().any(has_char),
        _ => false,
    }
}
