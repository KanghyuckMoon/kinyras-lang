//! Between values and the text of files: `read_json`, `write_toml` and the like, for shapes written `as data`.
//!
//! Exported Rust derives serde's traits. Here the same traits are written by hand over the places of values, and make the same calls
//! as the derived ones, so that text, answers and messages are the same with and without a build.
//! `tests/serial.rs` compares the two.
use crate::rt::{self, List, World, put_text, size, text};
use crate::syntax;
use crate::tir::{Alt, Data, Form, Keyed, Shape, Type};
use serde::de::value::{MapDeserializer, SeqDeserializer};
use serde::de::{self, DeserializeSeed, Deserializer, EnumAccess, IntoDeserializer, MapAccess, SeqAccess, Unexpected, VariantAccess, Visitor};
use serde::ser::{Serialize, SerializeSeq, SerializeMap, SerializeStruct, SerializeStructVariant, SerializeTuple, SerializeTupleVariant, Serializer};
use serde::{Deserialize, de::Error as _};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Mutex, OnceLock};

/// What is wrong, why, and how to put it right
type No = (String, String, String);

/// A name as serde's `rename_all` writes it
fn styled(n: &str, how: &str, alternative: bool) -> String {
    // the words with `_` between them
    let mut snake = String::new();
    for (i, c) in n.char_indices() {
        if alternative && i > 0 && c.is_uppercase() {
            snake.push('_');
        }
        snake.push(if alternative { c.to_ascii_lowercase() } else { c });
    }
    let pascal = || if alternative { n.to_string() } else {
        n.split('_').map(|w| w[..w.len().min(1)].to_ascii_uppercase() + &w[w.len().min(1)..]).collect()
    };
    match how {
        "lowercase" => if alternative { n.to_ascii_lowercase() } else { n.into() },
        "UPPERCASE" => n.to_ascii_uppercase(),
        "PascalCase" => pascal(),
        "camelCase" => {
            let p = pascal();
            p[..1].to_ascii_lowercase() + &p[1..]
        }
        "SCREAMING_SNAKE_CASE" => snake.to_ascii_uppercase(),
        "kebab-case" => snake.replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => snake.to_ascii_uppercase().replace('_', "-"),
        _ => snake,
    }
}
/// How this shape stands in a file
pub fn form(s: &Shape, d: &syntax::InFile) -> Form {
    let key = |n: &str, short: &str, alternative: Option<bool>| match (d.keys.iter().find(|k| k.0 == n), &d.names, alternative) {
        (Some(k), ..) => k.1.clone(),
        (_, Some(how), Some(a)) => styled(short, how, a),
        _ => short.into(),
    };
    Form {
        open: d.open,
        tag: d.tag.clone(),
        // `names` is for the alternatives of a choice, not for their fields
        keys: (0..s.fields.len()).map(|k| key(&s.fields[k].0, if s.choice.is_empty() { &s.fields[k].0 } else { s.short(k) }, s.choice.is_empty().then_some(false))).collect(),
        alts: s.choice.iter().map(|a| key(&a.name, &a.name, Some(true))).collect(),
        omit: s.fields.iter().map(|f| d.omit.contains(&f.0)).collect(),
    }
}
/// Whether files can hold this type
pub fn can(t: &Type, shapes: &[Shape]) -> Result<(), No> {
    let no = |what: String, why: &str, fix: String| Err((what, why.into(), fix));
    match t {
        Type::Unit | Type::Never => no("there is no value to read or write".into(), "it gives nothing", "give it a value".into()),
        Type::Array(e, n) if *n > 32 => no(format!("files cannot hold {}", t.say(shapes)), "an array in a file has at most 32 items", format!("use a list: [{}]", e.say(shapes))),
        Type::List(t) | Type::Opt(t) | Type::Array(t, _) | Type::Ref(t) => can(t, shapes),
        Type::Arc(t) => no(format!("files cannot hold {}", Type::Arc(t.clone()).say(shapes)), "a file would hold it once for each that shares it", format!("keep {} in the shape for files, and share it after reading", t.say(shapes))),
        Type::Tuple(v) => v.iter().try_for_each(|t| can(t, shapes)),
        Type::Map(k, v) if **v != Type::Unit => if **k == Type::Str || k.whole() { can(v, shapes) } else {
            no(format!("files cannot hold {}", t.say(shapes)), "the names in a file are strings", format!("use map<str, {}>, or a list of pairs", v.say(shapes)))
        },
        Type::Map(k, _) => can(k, shapes),
        Type::Shape(i) if shapes[*i].json() => Ok(()),
        Type::Shape(i) if shapes[*i].form.is_none() => {
            let n = &shapes[*i].name;
            if shapes[*i].tried() { no(format!("files cannot hold {n}"), "it says whether something worked", "take the answer out first".into()) } else { no(format!("`{n}` is not for files"), "only shapes that say so are read and written, because their names then stand in files", format!("value {n} as data {{ .. }}")) }
        }
        _ => Ok(()),
    }
}
/// Whether what is written `as data` can be
pub fn fits(s: &Shape, shapes: &[Shape]) -> Result<(), No> {
    let f = s.form.as_ref().unwrap();
    if s.opaque() {
        return Err((format!("`{}` stands for an outside thing", s.name), "its number means nothing in a file".into(), "remove `as data`".into()));
    }
    s.fields.iter().try_for_each(|x| can(&x.1, shapes))?;
    let mut groups: Vec<Vec<&String>> = vec![f.alts.iter().collect()];
    if s.choice.is_empty() {
        groups.push(f.keys.iter().collect());
    }
    for a in &s.choice {
        if f.tag.is_some() && a.tuple {
            return Err((format!("`{}::{}` cannot stand beside a tag", s.name, a.name), "with a tag, the fields of an alternative need names".into(), format!("{} {{ name: type }}", a.name)));
        }
        groups.push(f.keys[a.fields.clone()].iter().chain(&f.tag).collect());
    }
    for g in groups {
        let mut seen = HashSet::new();
        if let Some(n) = g.into_iter().find(|n| !seen.insert(*n)) {
            return Err((format!("`{}` has two names \"{n}\" in files", s.name), "one name has one meaning".into(), "rename one".into()));
        }
    }
    Ok(())
}
/// Fields with a default in the shapes that this type holds, in a fixed order
pub fn given(t: &Type, shapes: &[Shape]) -> Vec<(usize, usize)> {
    fn look(t: &Type, shapes: &[Shape], seen: &mut Vec<usize>) {
        match t {
            Type::List(t) | Type::Opt(t) | Type::Array(t, _) | Type::Ref(t) | Type::Arc(t) => look(t, shapes, seen),
            Type::Tuple(v) => v.iter().for_each(|t| look(t, shapes, seen)),
            Type::Map(k, v) => [k, v].into_iter().for_each(|t| look(t, shapes, seen)),
            Type::Shape(i) if !seen.contains(i) => {
                seen.push(*i);
                shapes[*i].fields.iter().for_each(|f| look(&f.1, shapes, seen));
            }
            _ => {}
        }
    }
    let mut seen = Vec::new();
    look(t, shapes, &mut seen);
    seen.into_iter().filter(|i| shapes[*i].choice.is_empty()).flat_map(|i| (0..shapes[i].fields.len()).filter(move |k| shapes[i].defaults[*k].is_some()).map(move |k| (i, k))).collect()
}

/// serde wants names that stay
fn stay(s: &str) -> &'static str {
    static ALL: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut all = ALL.get_or_init(Mutex::default).lock().unwrap();
    if let Some(x) = all.get(s) {
        return x;
    }
    let x: &'static str = Box::leak(s.into());
    all.insert(x);
    x
}
fn stay_all(v: &[String]) -> &'static [&'static str] {
    static ALL: OnceLock<Mutex<HashMap<Vec<String>, &'static [&'static str]>>> = OnceLock::new();
    ALL.get_or_init(Mutex::default).lock().unwrap().entry(v.to_vec()).or_insert_with(|| Box::leak(v.iter().map(|s| stay(s)).collect()))
}

type Given = HashMap<(usize, usize), *const u8>;
/// The place of a value and what is needed to understand it
#[derive(Clone, Copy)]
struct At<'a> {
    t: &'a Type,
    w: &'a World,
    given: &'a Given,
    p: *mut u8,
}
impl<'a> At<'a> {
    fn on(&self, t: &'a Type, o: usize) -> At<'a> {
        At { t, p: unsafe { self.p.add(o) }, ..*self }
    }
    fn get<T>(&self) -> T {
        unsafe { self.p.cast::<T>().read_unaligned() }
    }
    fn put<T>(&self, x: T) {
        unsafe { self.p.cast::<T>().write_unaligned(x) }
    }
    /// Field `k` of the shape here
    fn field(&self, i: usize, k: usize) -> At<'a> {
        let f = &self.w.shapes[i].fields;
        self.on(&f[k].1, f[..k].iter().map(|f| size(&f.1, &self.w.shapes)).sum())
    }
    /// A map was filled as its file has it
    fn sorted(&self) {
        if let Type::Map(..) = self.t {
            rt::keyed(Keyed::Of as i64, self.t, [self.p].as_ptr(), self.p);
        }
    }
    fn omitted(&self, i: usize, k: usize) -> bool {
        let s = &self.w.shapes[i];
        let at = self.field(i, k);
        s.form.as_ref().unwrap().omit[k] && match self.given.get(&(i, k)) {
            Some(d) => unsafe { rt::equal(at.t, self.w, at.p, *d) },
            None => at.get::<u8>() == 0,
        }
    }
}

impl Serialize for At<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let row = |s: S, v: Vec<At>| {
            let mut x = s.serialize_tuple(v.len())?;
            v.iter().try_for_each(|a| x.serialize_element(a))?;
            x.end()
        };
        match self.t {
            Type::Ref(_) | Type::Arc(_) => unreachable!("erased before machine code"),
            Type::Unit | Type::Never => s.serialize_unit(),
            Type::Bool => (self.get::<u8>() != 0).serialize(s),
            Type::Int => self.get::<i64>().serialize(s),
            Type::Small(crate::tir::Small::I32) => self.get::<i32>().serialize(s),
            Type::Small(_) => self.get::<u32>().serialize(s),
            Type::F32 => self.get::<f32>().serialize(s),
            Type::F64 => self.get::<f64>().serialize(s),
            Type::V2 => self.get::<[f32; 2]>().serialize(s),
            Type::V3 => self.get::<[f32; 3]>().serialize(s),
            Type::Str => unsafe { text(self.p) }.serialize(s),
            Type::Map(k, v) => {
                let x = self.get::<List>();
                let (ks, n) = (size(k, &self.w.shapes), size(k, &self.w.shapes) + size(v, &self.w.shapes));
                let at = |i: usize, o: usize, t| At { t, p: unsafe { x.ptr.add(i * n + o) }, ..*self };
                if **v == Type::Unit {
                    let mut o = s.serialize_seq(Some(x.len as usize))?;
                    (0..x.len as usize).try_for_each(|i| o.serialize_element(&at(i, 0, k)))?;
                    return o.end();
                }
                let mut o = s.serialize_map(Some(x.len as usize))?;
                (0..x.len as usize).try_for_each(|i| o.serialize_entry(&at(i, 0, k), &at(i, ks, v)))?;
                o.end()
            }
            Type::List(e) => {
                let (x, n) = (self.get::<List>(), size(e, &self.w.shapes));
                let mut o = s.serialize_seq(Some(x.len as usize))?;
                for i in 0..x.len as usize {
                    o.serialize_element(&At { t: e, p: unsafe { x.ptr.add(i * n) }, ..*self })?;
                }
                o.end()
            }
            Type::Array(e, n) => row(s, (0..*n).map(|i| self.on(e, i * size(e, &self.w.shapes))).collect()),
            Type::Opt(e) => if self.get::<u8>() == 0 { s.serialize_none() } else { s.serialize_some(&self.on(e, 4)) },
            Type::Tuple(v) => {
                let mut o = 0;
                row(s, v.iter().map(|e| { let a = self.on(e, o); o += size(e, &self.w.shapes); a }).collect())
            }
            Type::Shape(i) if self.w.shapes[*i].json() => {
                let sh = &self.w.shapes[*i];
                let a = &sh.choice[self.get::<i64>() as usize];
                let at = || self.field(*i, a.fields.start);
                match a.name.as_str() {
                    "Null" => s.serialize_unit(),
                    // a whole number too large for i64, by its bits
                    "U64" => s.serialize_u64(at().get()),
                    _ => at().serialize(s),
                }
            }
            Type::Shape(i) => {
                let sh = &self.w.shapes[*i];
                let (name, f) = (stay(&sh.name), sh.form.as_ref().unwrap());
                if sh.choice.is_empty() {
                    let v: Vec<usize> = (0..sh.fields.len()).filter(|k| !self.omitted(*i, *k)).collect();
                    let mut o = s.serialize_struct(name, v.len())?;
                    for k in 0..sh.fields.len() {
                        if v.contains(&k) { o.serialize_field(stay(&f.keys[k]), &self.field(*i, k))? } else { o.skip_field(stay(&f.keys[k]))? }
                    }
                    return o.end();
                }
                let n = self.get::<i64>() as usize;
                let (a, alt) = (&sh.choice[n], stay(&f.alts[n]));
                if let Some(tag) = &f.tag {
                    let mut o = s.serialize_struct(name, a.fields.len() + 1)?;
                    o.serialize_field(stay(tag), alt)?;
                    a.fields.clone().try_for_each(|k| o.serialize_field(stay(&f.keys[k]), &self.field(*i, k)))?;
                    return o.end();
                }
                match (a.tuple, a.fields.len()) {
                    (false, 0) => s.serialize_unit_variant(name, n as u32, alt),
                    (true, 1) => s.serialize_newtype_variant(name, n as u32, alt, &self.field(*i, a.fields.start)),
                    (true, m) => {
                        let mut o = s.serialize_tuple_variant(name, n as u32, alt, m)?;
                        a.fields.clone().try_for_each(|k| o.serialize_field(&self.field(*i, k)))?;
                        o.end()
                    }
                    (false, m) => {
                        let mut o = s.serialize_struct_variant(name, n as u32, alt, m)?;
                        a.fields.clone().try_for_each(|k| o.serialize_field(stay(&f.keys[k]), &self.field(*i, k)))?;
                        o.end()
                    }
                }
            }
        }
    }
}

fn leaf<'de, T: Deserialize<'de>, D: Deserializer<'de>>(at: At, d: D) -> Result<(), D::Error> {
    T::deserialize(d).map(|x| at.put(x))
}
impl<'de> DeserializeSeed<'de> for At<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        use crate::tir::Small;
        match self.t {
            Type::Ref(_) | Type::Arc(_) => unreachable!("erased before machine code"),
            Type::Unit | Type::Never => Ok(()),
            Type::Bool => bool::deserialize(d).map(|x| self.put(u32::from(x))),
            Type::Int => leaf::<i64, D>(self, d),
            // a small integer takes 4 bytes, filled up with zeros
            Type::Small(Small::U8) => u8::deserialize(d).map(|x| self.put(u32::from(x))),
            Type::Small(Small::U16) => u16::deserialize(d).map(|x| self.put(u32::from(x))),
            Type::Small(Small::U32) => leaf::<u32, D>(self, d),
            Type::Small(Small::I32) => leaf::<i32, D>(self, d),
            Type::F32 => leaf::<f32, D>(self, d),
            Type::F64 => leaf::<f64, D>(self, d),
            Type::V2 => leaf::<[f32; 2], D>(self, d),
            Type::V3 => leaf::<[f32; 3], D>(self, d),
            Type::Str => String::deserialize(d).map(|x| unsafe { put_text(&x, self.p) }),
            Type::Map(_, v) => if **v == Type::Unit { d.deserialize_seq(Whole(self)) } else { d.deserialize_map(Whole(self)) },
            Type::List(_) => d.deserialize_seq(Whole(self)),
            Type::Array(_, n) => d.deserialize_tuple(*n, Whole(self)),
            Type::Opt(_) => d.deserialize_option(Whole(self)),
            Type::Tuple(v) => d.deserialize_tuple(v.len(), Whole(self)),
            Type::Shape(i) if self.w.shapes[*i].json() => d.deserialize_any(Loose(self, *i)),
            Type::Shape(i) => {
                let s = &self.w.shapes[*i];
                let f = s.form.as_ref().unwrap();
                if s.choice.is_empty() {
                    return d.deserialize_struct(stay(&s.name), stay_all(&f.keys), Fields { at: self, i: *i, alt: None });
                }
                if f.tag.is_some() { Tagged(self, *i).read(d) } else { d.deserialize_enum(stay(&s.name), stay_all(&f.alts), Whole(self)) }
            }
        }
    }
}

/// A `Json`, read as serde_json reads its `Value`
struct Loose<'a>(At<'a>, usize);
impl<'a> Loose<'a> {
    /// The place of what this alternative holds
    fn on(&self, name: &str) -> At<'a> {
        let s = &self.0.w.shapes[self.1];
        let n = s.choice.iter().position(|a| a.name == name).unwrap();
        choose(self.0, n);
        self.0.field(self.1, s.choice[n].fields.start.min(s.fields.len() - 1))
    }
}
impl<'de> Visitor<'de> for Loose<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any valid JSON value")
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        self.on("Null");
        Ok(())
    }
    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        self.visit_unit()
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        self.0.deserialize(d)
    }
    fn visit_bool<E: de::Error>(self, x: bool) -> Result<(), E> {
        self.on("Bool").put(u32::from(x));
        Ok(())
    }
    fn visit_i64<E: de::Error>(self, x: i64) -> Result<(), E> {
        self.on("Int").put(x);
        Ok(())
    }
    fn visit_u64<E: de::Error>(self, x: u64) -> Result<(), E> {
        self.on(if i64::try_from(x).is_ok() { "Int" } else { "U64" }).put(x);
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, x: f64) -> Result<(), E> {
        if !x.is_finite() { return self.visit_unit(); }
        self.on("Num").put(x);
        Ok(())
    }
    fn visit_str<E: de::Error>(self, x: &str) -> Result<(), E> {
        unsafe { put_text(x, self.on("Str").p) };
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, a: A) -> Result<(), A::Error> {
        Whole(self.on("List")).visit_seq(a)
    }
    fn visit_map<A: MapAccess<'de>>(self, a: A) -> Result<(), A::Error> {
        Whole(self.on("Map")).visit_map(a)
    }
}
/// A `Json` for the host
pub unsafe fn loose(t: &Type, w: &World, p: *const u8) -> serde_json::Value {
    serde_json::to_value(At { t, w, given: &Given::new(), p: p.cast_mut() }).unwrap_or_default()
}
/// A `Json` from the host
pub unsafe fn loosen(j: &serde_json::Value, t: &Type, w: &World, p: *mut u8) {
    // every value of serde_json fits
    let _ = At { t, w, given: &Given::new(), p }.deserialize(j);
}

/// Everything but shapes
struct Whole<'a>(At<'a>);
impl<'de> Visitor<'de> for Whole<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0.t {
            Type::Array(_, n) => write!(f, "an array of length {n}"),
            Type::Tuple(v) => write!(f, "a tuple of size {}", v.len()),
            Type::Opt(_) => f.write_str("option"),
            Type::Map(_, v) if **v != Type::Unit => f.write_str("a map"),
            Type::Shape(i) => write!(f, "enum {}", self.0.w.shapes[*i].name),
            _ => f.write_str("a sequence"),
        }
    }
    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        self.0.put(0u32);
        Ok(())
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        self.visit_none()
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        let Type::Opt(t) = self.0.t else { return Err(D::Error::custom("not an option")) };
        self.0.put(1u32);
        self.0.on(t, 4).deserialize(d)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        let (at, shapes) = (self.0, &self.0.w.shapes);
        let parts: Vec<&Type> = match at.t {
            Type::List(e) | Type::Map(e, _) => {
                let n = size(e, shapes);
                let mut x = List::new(std::ptr::null_mut(), 0, 0);
                loop {
                    // an item is made in its place, or nowhere
                    if x.len == x.cap {
                        rt::grow(&mut x, n as i64, x.len + 1);
                    }
                    if a.next_element_seed(At { t: e, p: unsafe { x.ptr.add(x.len as usize * n) }, ..at })?.is_none() {
                        at.put(x);
                        at.sorted();
                        return Ok(());
                    }
                    x.len += 1;
                }
            }
            Type::Array(e, n) => vec![&**e; *n],
            Type::Tuple(v) => v.iter().collect(),
            _ => return Err(A::Error::custom("not a list")),
        };
        let mut o = 0;
        for (k, t) in parts.into_iter().enumerate() {
            if a.next_element_seed(at.on(t, o))?.is_none() {
                return Err(A::Error::invalid_length(k, &self));
            }
            o += size(t, shapes);
        }
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        let at = self.0;
        let Type::Map(k, v) = at.t else { return Err(A::Error::invalid_type(Unexpected::Map, &self)) };
        let (ks, n) = (size(k, &at.w.shapes), size(k, &at.w.shapes) + size(v, &at.w.shapes));
        let mut x = List::new(std::ptr::null_mut(), 0, 0);
        loop {
            if x.len == x.cap {
                rt::grow(&mut x, n as i64, x.len + 1);
            }
            let p = unsafe { x.ptr.add(x.len as usize * n) };
            if a.next_key_seed(At { t: k, p, ..at })?.is_none() {
                at.put(x);
                at.sorted();
                return Ok(());
            }
            a.next_value_seed(At { t: v, p: unsafe { p.add(ks) }, ..at })?;
            x.len += 1;
        }
    }
    fn visit_enum<A: EnumAccess<'de>>(self, a: A) -> Result<(), A::Error> {
        let at = self.0;
        let Type::Shape(i) = at.t else { return Err(A::Error::custom("not a choice")) };
        let s = &at.w.shapes[*i];
        let f = s.form.as_ref().unwrap();
        let (n, v) = a.variant_seed(Key { names: &f.alts, alternative: true, open: false })?;
        let n = n.unwrap();
        choose(at, n);
        let alt = &s.choice[n];
        match (alt.tuple, alt.fields.len()) {
            (false, 0) => v.unit_variant(),
            (true, 1) => v.newtype_variant_seed(at.field(*i, alt.fields.start)),
            (true, m) => v.tuple_variant(m, Fields { at, i: *i, alt: Some(alt) }),
            _ => v.struct_variant(stay_all(&f.keys[alt.fields.clone()]), Fields { at, i: *i, alt: Some(alt) }),
        }
    }
}
/// Writes the number of the alternative, and what the fields of the others hold
fn choose(at: At, n: usize) {
    unsafe {
        std::ptr::write_bytes(at.p, 0, size(at.t, &at.w.shapes));
    }
    at.put(n as i64);
}

/// The name of a field or an alternative: its number, or none if it is not known and may be passed over
struct Key<'a> {
    names: &'a [String],
    alternative: bool,
    open: bool,
}
impl<'de> DeserializeSeed<'de> for Key<'_> {
    type Value = Option<usize>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Option<usize>, D::Error> {
        d.deserialize_identifier(self)
    }
}
impl Visitor<'_> for Key<'_> {
    type Value = Option<usize>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if self.alternative { "variant identifier" } else { "field identifier" })
    }
    fn visit_str<E: de::Error>(self, x: &str) -> Result<Option<usize>, E> {
        match self.names.iter().position(|n| n == x) {
            None if self.alternative => Err(E::unknown_variant(x, stay_all(self.names))),
            None if !self.open => Err(E::unknown_field(x, stay_all(self.names))),
            k => Ok(k),
        }
    }
}

/// The fields of a shape, or of one alternative
struct Fields<'a> {
    at: At<'a>,
    i: usize,
    alt: Option<&'a Alt>,
}
impl Fields<'_> {
    fn range(&self) -> std::ops::Range<usize> {
        self.alt.map_or(0..self.at.w.shapes[self.i].fields.len(), |a| a.fields.clone())
    }
    /// What a field that is not in the file holds. False if it must be there
    fn default(&self, k: usize) -> bool {
        let at = self.at.field(self.i, k);
        match (self.at.given.get(&(self.i, k)), at.t) {
            (Some(d), _) if self.alt.is_none() => unsafe { rt::deep(at.t, at.w, *d, at.p) },
            (_, Type::Opt(_)) => at.put(0u32),
            _ => return false,
        }
        true
    }
}
impl<'de> Visitor<'de> for Fields<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let s = &self.at.w.shapes[self.i];
        match self.alt {
            None => write!(f, "struct {}", s.name),
            Some(a) => write!(f, "{} variant {}::{}", if a.tuple { "tuple" } else { "struct" }, s.name, a.name),
        }
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        let r = self.range();
        for (n, k) in r.clone().enumerate() {
            if a.next_element_seed(self.at.field(self.i, k))?.is_none() && !(self.alt.is_none() && self.at.given.contains_key(&(self.i, k)) && self.default(k)) {
                struct Want<'a, 'b>(&'a Fields<'b>, usize);
                impl de::Expected for Want<'_, '_> {
                    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                        Visitor::expecting(self.0, f)?;
                        write!(f, " with {} element{}", self.1, if self.1 == 1 { "" } else { "s" })
                    }
                }
                return Err(A::Error::invalid_length(n, &Want(&self, r.len())));
            }
        }
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        let f = self.at.w.shapes[self.i].form.as_ref().unwrap();
        let r = self.range();
        let names = &f.keys[r.clone()];
        let mut got = vec![false; names.len()];
        while let Some(k) = a.next_key_seed(Key { names, alternative: false, open: f.open })? {
            let Some(k) = k else {
                a.next_value::<de::IgnoredAny>()?;
                continue;
            };
            if std::mem::replace(&mut got[k], true) {
                return Err(A::Error::duplicate_field(stay(&names[k])));
            }
            a.next_value_seed(self.at.field(self.i, r.start + k))?;
        }
        match (0..names.len()).find(|k| !got[*k] && !self.default(r.start + k)) {
            Some(k) => Err(A::Error::missing_field(stay(&names[k]))),
            None => Ok(()),
        }
    }
}

/// A choice whose alternative is named by a field. The field may come last, so the others are held until then
struct Tagged<'a>(At<'a>, usize);
impl Tagged<'_> {
    fn read<'de, D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        let (at, i) = (self.0, self.1);
        // what goes wrong from here on has no place in the file: the parts were held
        let (n, rest) = d.deserialize_any(self)?;
        choose(at, n);
        let alt = &at.w.shapes[i].choice[n];
        if alt.fields.is_empty() { Ok(()) } else { Holding(rest, PhantomData).deserialize_any(Fields { at, i, alt: Some(alt) }) }
    }
}
impl<'de> Visitor<'de> for Tagged<'_> {
    type Value = (usize, Held);
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "internally tagged enum {}", self.0.w.shapes[self.1].name)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
        let f = self.0.w.shapes[self.1].form.as_ref().unwrap();
        let n = a.next_element_seed(Key { names: &f.alts, alternative: true, open: false })?.flatten();
        Ok((n.ok_or_else(|| A::Error::missing_field(stay(f.tag.as_ref().unwrap())))?, Hold.visit_seq(a)?))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
        let f = self.0.w.shapes[self.1].form.as_ref().unwrap();
        let tag = stay(f.tag.as_ref().unwrap());
        let (mut n, mut rest) = (None, Vec::new());
        while let Some(k) = a.next_key::<String>()? {
            if k != tag {
                rest.push((Held::Str(k), a.next_value_seed(Hold)?));
            } else if n.is_some() {
                return Err(A::Error::duplicate_field(tag));
            } else {
                n = a.next_value_seed(Key { names: &f.alts, alternative: true, open: false })?;
            }
        }
        Ok((n.ok_or_else(|| A::Error::missing_field(tag))?, Held::Map(rest)))
    }
}

/// Part of a file whose shape is not known yet (serde has its own, but keeps it to itself)
enum Held {
    Unit,
    Bool(bool),
    U64(u64),
    I64(i64),
    F64(f64),
    Str(String),
    Seq(Vec<Held>),
    Map(Vec<(Held, Held)>),
}
impl Held {
    fn seen(&self) -> Unexpected<'_> {
        match self {
            Held::Unit => Unexpected::Unit,
            Held::Bool(x) => Unexpected::Bool(*x),
            Held::U64(x) => Unexpected::Unsigned(*x),
            Held::I64(x) => Unexpected::Signed(*x),
            Held::F64(x) => Unexpected::Float(*x),
            Held::Str(x) => Unexpected::Str(x),
            Held::Seq(_) => Unexpected::Seq,
            Held::Map(_) => Unexpected::Map,
        }
    }
}
struct Hold;
impl<'de> DeserializeSeed<'de> for Hold {
    type Value = Held;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Held, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Hold {
    type Value = Held;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any value")
    }
    fn visit_unit<E>(self) -> Result<Held, E> {
        Ok(Held::Unit)
    }
    fn visit_bool<E>(self, x: bool) -> Result<Held, E> {
        Ok(Held::Bool(x))
    }
    fn visit_u64<E>(self, x: u64) -> Result<Held, E> {
        Ok(Held::U64(x))
    }
    fn visit_i64<E>(self, x: i64) -> Result<Held, E> {
        Ok(Held::I64(x))
    }
    fn visit_f64<E>(self, x: f64) -> Result<Held, E> {
        Ok(Held::F64(x))
    }
    fn visit_str<E>(self, x: &str) -> Result<Held, E> {
        Ok(Held::Str(x.into()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Held, A::Error> {
        let mut v = Vec::new();
        while let Some(x) = a.next_element_seed(Hold)? {
            v.push(x);
        }
        Ok(Held::Seq(v))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Held, A::Error> {
        let mut v = Vec::new();
        while let Some(k) = a.next_key_seed(Hold)? {
            v.push((k, a.next_value_seed(Hold)?));
        }
        Ok(Held::Map(v))
    }
}

/// Reads what was held, with the errors of `E`
struct Holding<E>(Held, PhantomData<E>);
impl<'de, E: de::Error> IntoDeserializer<'de, E> for Held {
    type Deserializer = Holding<E>;
    fn into_deserializer(self) -> Holding<E> {
        Holding(self, PhantomData)
    }
}
impl<'de, E: de::Error> Deserializer<'de> for Holding<E> {
    type Error = E;
    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, E> {
        match self.0 {
            Held::Unit => v.visit_unit(),
            Held::Bool(x) => v.visit_bool(x),
            Held::U64(x) => v.visit_u64(x),
            Held::I64(x) => v.visit_i64(x),
            Held::F64(x) => v.visit_f64(x),
            Held::Str(x) => v.visit_string(x),
            Held::Seq(x) => {
                let mut a = SeqDeserializer::new(x.into_iter());
                let r = v.visit_seq(&mut a)?;
                a.end().map(|()| r)
            }
            Held::Map(x) => {
                let mut a = MapDeserializer::new(x.into_iter());
                let r = v.visit_map(&mut a)?;
                a.end().map(|()| r)
            }
        }
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, E> {
        if let Held::Unit = self.0 { v.visit_unit() } else { v.visit_some(self) }
    }
    fn deserialize_enum<V: Visitor<'de>>(self, _: &'static str, _: &'static [&'static str], v: V) -> Result<V::Value, E> {
        match self.0 {
            Held::Map(mut x) if x.len() == 1 => {
                let (k, x) = x.remove(0);
                v.visit_enum(Chosen(k, Some(x), PhantomData))
            }
            Held::Map(_) => Err(E::invalid_value(Unexpected::Map, &"map with a single key")),
            k @ Held::Str(_) => v.visit_enum(Chosen(k, None, PhantomData)),
            x => Err(E::invalid_type(x.seen(), &"string or map")),
        }
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit unit_struct newtype_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}
struct Chosen<E>(Held, Option<Held>, PhantomData<E>);
impl<'de, E: de::Error> EnumAccess<'de> for Chosen<E> {
    type Error = E;
    type Variant = Self;
    fn variant_seed<S: DeserializeSeed<'de>>(self, s: S) -> Result<(S::Value, Self), E> {
        let k = s.deserialize(Holding(self.0, PhantomData))?;
        Ok((k, Chosen(Held::Unit, self.1, PhantomData)))
    }
}
impl<'de, E: de::Error> VariantAccess<'de> for Chosen<E> {
    type Error = E;
    fn unit_variant(self) -> Result<(), E> {
        self.1.map_or(Ok(()), |x| serde::Deserialize::deserialize(Holding(x, PhantomData)))
    }
    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, s: S) -> Result<S::Value, E> {
        s.deserialize(Holding(self.1.ok_or_else(|| E::invalid_type(Unexpected::UnitVariant, &"newtype variant"))?, PhantomData))
    }
    fn tuple_variant<V: Visitor<'de>>(self, _: usize, v: V) -> Result<V::Value, E> {
        match self.1 {
            Some(x @ Held::Seq(_)) => Holding(x, PhantomData).deserialize_any(v),
            x => Err(E::invalid_type(x.as_ref().map_or(Unexpected::UnitVariant, Held::seen), &"tuple variant")),
        }
    }
    fn struct_variant<V: Visitor<'de>>(self, _: &'static [&'static str], v: V) -> Result<V::Value, E> {
        match self.1 {
            Some(x @ (Held::Seq(_) | Held::Map(_))) => Holding(x, PhantomData).deserialize_any(v),
            x => Err(E::invalid_type(x.as_ref().map_or(Unexpected::UnitVariant, Held::seen), &"struct variant")),
        }
    }
}

/// What machine code calls: which way (`Data`), the type read (`T!`) or written, the places of the value or text and of the defaults, the place of the answer
pub extern "C" fn data(way: i64, t: *const Type, args: *const *const u8, out: *mut u8) {
    let w = rt::world();
    let d = [Data::ReadJson, Data::ReadToml, Data::WriteJson, Data::WriteJsonPretty, Data::WriteToml, Data::ToJson, Data::FromJson][way as usize];
    let t = unsafe { &*t };
    let from = unsafe { args.read() };
    let held = match t { Type::Shape(i) if d.reads() => &w.shapes[*i].fields[1].1, _ => t };
    let defaults: Given = given(held, &w.shapes).into_iter().enumerate().map(|(n, k)| (k, unsafe { args.add(n + 1).read() })).collect();
    // the choice `T!`: its number, the answer, the reason
    let failed = |held: &Type, why: String| unsafe {
        let n = size(held, &w.shapes);
        std::ptr::write_bytes(out, 0, 8 + n);
        out.cast::<i64>().write_unaligned(1);
        put_text(&why, out.add(8 + n));
    };
    let done = |held: &Type| unsafe {
        out.cast::<i64>().write_unaligned(0);
        put_text("", out.add(8 + size(held, &w.shapes)));
    };
    if d.reads() {
        let at = At { t: held, w, given: &defaults, p: unsafe { out.add(8) } };
        let r = if d == Data::FromJson {
            let i = w.shapes.iter().position(Shape::json).unwrap();
            let j = unsafe { loose(&Type::Shape(i), w, from) };
            at.deserialize(&j).map_err(|e| e.to_string())
        } else if d == Data::ReadToml { at.deserialize(toml::Deserializer::new(unsafe { text(from) })).map_err(|e| e.to_string()) } else {
            let mut x = serde_json::Deserializer::from_str(unsafe { text(from) });
            at.deserialize(&mut x).and_then(|()| x.end()).map_err(|e| e.to_string())
        };
        return match r { Ok(()) => done(held), Err(e) => failed(held, e) };
    }
    let at = At { t, w, given: &defaults, p: from.cast_mut() };
    let put = |o: usize, s: &str| unsafe { put_text(s, out.add(o)) };
    match d {
        Data::WriteToml => match toml::to_string(&at) {
            Ok(s) => { done(&Type::Str); put(8, &s) }
            Err(e) => failed(&Type::Str, e.to_string()),
        },
        Data::ToJson => {
            let i = w.shapes.iter().position(Shape::json).unwrap();
            unsafe { loosen(&serde_json::to_value(at).unwrap(), &Type::Shape(i), w, out) }
        }
        Data::WriteJsonPretty => put(0, &serde_json::to_string_pretty(&at).unwrap()),
        _ => put(0, &serde_json::to_string(&at).unwrap()),
    }
}
