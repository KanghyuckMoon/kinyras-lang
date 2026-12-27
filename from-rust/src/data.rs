//! Shapes that files hold: what serde's attributes say, as `as data`.
use crate::translate::{Tx, field, name_of};
use crate::types::{Ty, Types};
use crate::world::{Id, What};
use std::collections::HashMap;

/// `rename = "x"` and its like, of all `#[serde(..)]` of an item. None if something in them is not understood
fn said(a: &[syn::Attribute], known: &[&str]) -> Option<HashMap<String, String>> {
    let mut out = HashMap::new();
    for a in a.iter().filter(|a| a.path().is_ident("serde")) {
        a.parse_nested_meta(|m| {
            let n = m.path.get_ident().map(|i| i.to_string()).filter(|n| known.contains(&n.as_str())).ok_or_else(|| m.error("another word"))?;
            let v = if m.input.peek(syn::Token![=]) { m.value()?.parse::<syn::LitStr>()?.value() } else { String::new() };
            out.insert(n, v);
            Ok(())
        }).ok()?;
    }
    Some(out)
}
fn derives(a: &[syn::Attribute], what: &str) -> bool {
    a.iter().filter(|a| a.path().is_ident("derive")).any(|a| quote::ToTokens::to_token_stream(a).to_string().contains(what))
}
const WHOLE: &[&str] = &["rename_all", "deny_unknown_fields", "default", "tag"];
const FIELD: &[&str] = &["rename", "default", "skip_serializing_if"];

impl Types<'_> {
    /// Whether serde reads and writes the shape the way `as data` does
    pub fn data(&self, id: Id) -> bool {
        if let Some(d) = self.datas.borrow().get(&id) {
            return *d;
        }
        // a shape that holds itself in a list depends on the rest
        self.datas.borrow_mut().insert(id, true);
        let r = self.is_data(id).unwrap_or(false);
        self.datas.borrow_mut().insert(id, r);
        r
    }
    fn is_data(&self, id: Id) -> Option<bool> {
        let i = &self.w.items[id];
        let (attrs, fields, kind) = match &i.what {
            What::Struct(s) => (&s.attrs, s.fields.iter().collect::<Vec<_>>(), matches!(s.fields, syn::Fields::Named(_))),
            What::Enum(e) => (&e.attrs, e.variants.iter().flat_map(|v| &v.fields).collect(), true),
            _ => return Some(false),
        };
        let own = said(attrs, WHOLE)?;
        if !kind || self.vec(id).is_some() || !derives(attrs, "Serialize") && !derives(attrs, "Deserialize") || own.contains_key("default") && !derives(attrs, "Default") {
            return Some(false);
        }
        if let What::Enum(e) = &i.what {
            for v in &e.variants {
                said(&v.attrs, &["rename"])?;
            }
        }
        for f in fields {
            let a = said(&f.attrs, FIELD)?;
            let t = self.ty(&i.at, None, &f.ty);
            // serde writes one as two whole numbers
            if quote::ToTokens::to_token_stream(&f.ty).to_string().contains("Duration") {
                return Some(false);
            }
            let bare = a.contains_key("default") || own.contains_key("default");
            let fits = match a.get("skip_serializing_if").map(String::as_str) {
                None => true,
                Some("Option::is_none") => matches!(t, Ty::Opt(_)),
                Some("Vec::is_empty" | "String::is_empty" | "BTreeMap::is_empty" | "BTreeSet::is_empty") => bare && a.get("default").is_none_or(String::is_empty),
                _ => false,
            };
            if !fits || !self.holds(&t) || matches!(i.what, What::Enum(_)) && a.contains_key("default") {
                return Some(false);
            }
        }
        Some(true)
    }
    /// Whether `read_json` and `write_json` take the type
    pub fn holds(&self, t: &Ty) -> bool {
        match t {
            Ty::Bool | Ty::Int(_) | Ty::F32 | Ty::F64 | Ty::Str | Ty::Path | Ty::Json | Ty::Vec(None, _) => true,
            Ty::List(t) | Ty::Opt(t) | Ty::Arr(t, _) | Ty::Set(t) => self.holds(t),
            Ty::Tuple(v) => v.iter().all(|t| self.holds(t)),
            Ty::Map(k, v) => matches!(**k, Ty::Str | Ty::Int(_)) && self.holds(v),
            Ty::Shape(i) => self.data(*i),
            _ => false,
        }
    }
}

impl Tx<'_> {
    /// The shape with what its attributes say. None if it is an ordinary one
    pub fn data_shape(&mut self, id: Id) -> Option<String> {
        if !self.ts.data(id) || !self.ts.gaps(id).is_empty() {
            return None;
        }
        let ts = self.ts;
        let i = &ts.w.items[id];
        let attrs = match &i.what {
            What::Struct(s) => &s.attrs,
            What::Enum(s) => &s.attrs,
            _ => return None,
        };
        let own = said(attrs, WHOLE)?;
        let mut o = format!("value {} as data", name_of(id));
        if !own.contains_key("deny_unknown_fields") {
            o += " open";
        }
        for (rust, kin) in [("rename_all", "names"), ("tag", "tag")] {
            if let Some(v) = own.get(rust) {
                o += &format!(" {kin} {v:?}");
            }
        }
        o += " {\n";
        let every = own.contains_key("default");
        let one = |t: &mut Self, f: &syn::Field, name: Option<String>| -> Option<String> {
            let a = said(&f.attrs, FIELD)?;
            let ty = t.ts.ty(&t.at, None, &f.ty);
            let say = t.say(&ty);
            let mut s = name.map_or(String::new(), |n| format!("{}{}: ", field(&n), a.get("rename").map_or(String::new(), |r| format!(" as {r:?}"))));
            s += &say;
            if a.contains_key("default") || every {
                let d = match a.get("default").filter(|d| !d.is_empty()) {
                    Some(d) => {
                        let path: syn::ExprPath = syn::parse_str(d).ok()?;
                        t.apply_path(&path, Vec::new())
                    }
                    None => t.default(&ty, f.ty_span()),
                };
                s += &format!(" = {}", d.s);
            }
            if a.contains_key("skip_serializing_if") {
                s += " omit";
            }
            Some(s)
        };
        match &i.what {
            What::Struct(s) => {
                for f in &s.fields {
                    o += &format!("    {},\n", one(self, f, Some(f.ident.as_ref()?.to_string()))?);
                }
            }
            What::Enum(e) => {
                for v in &e.variants {
                    o += &format!("    {}{}", v.ident, said(&v.attrs, &["rename"])?.get("rename").map_or(String::new(), |r| format!(" as {r:?}")));
                    let parts = v.fields.iter().map(|f| one(self, f, f.ident.as_ref().map(|i| i.to_string()))).collect::<Option<Vec<_>>>()?.join(", ");
                    o += &match &v.fields {
                        syn::Fields::Named(_) => format!(" {{ {parts} }}"),
                        syn::Fields::Unnamed(_) => format!("({parts})"),
                        syn::Fields::Unit => String::new(),
                    };
                    o += ",\n";
                }
            }
            _ => {}
        }
        Some(o + "}\n")
    }
}
trait Spot {
    fn ty_span(&self) -> proc_macro2::Span;
}
impl Spot for syn::Field {
    fn ty_span(&self) -> proc_macro2::Span {
        syn::spanned::Spanned::span(&self.ty)
    }
}
