//! Between values and JSON. Used to exchange values with the host program and to show them.
use crate::rt::{List, World, alloc, size, text, word};
use crate::tir::{Shape, Type};
use serde_json::Value as J;

/// Turns the value at a place into JSON.
///
/// # Safety
/// `p` must point to a live value of type `t`.
pub unsafe fn to_json(t: &Type, w: &World, p: *const u8) -> J {
    unsafe {
        let f = |k: usize| J::from(f64::from(p.cast::<f32>().add(k).read_unaligned()));
        match t {
            Type::Unit | Type::Never => J::Null,
            Type::Bool => J::Bool(p.read() != 0),
            Type::Int => J::from(p.cast::<i64>().read_unaligned()),
            Type::F32 => f(0),
            Type::F64 => J::from(p.cast::<f64>().read_unaligned()),
            Type::V2 => J::Array(vec![f(0), f(1)]),
            Type::V3 => J::Array(vec![f(0), f(1), f(2)]),
            Type::Str => J::String(text(p.cast::<i64>().read_unaligned())),
            Type::List(e) => {
                let x = p.cast::<List>().read_unaligned();
                let s = size(e, &w.shapes);
                J::Array((0..x.len as usize).map(|i| to_json(e, w, x.ptr.add(i * s))).collect())
            }
            Type::Opt(e) => if p.read() == 0 { J::Null } else { to_json(e, w, p.add(4)) },
            Type::Tuple(v) => {
                let mut o = 0;
                J::Array(v.iter().map(|e| { let j = to_json(e, w, p.add(o)); o += size(e, &w.shapes); j }).collect())
            }
            Type::Shape(i) => {
                let mut o = 0;
                J::Object(w.shapes[*i].fields.iter().map(|(n, e)| { let j = to_json(e, w, p.add(o)); o += size(e, &w.shapes); (n.clone(), j) }).collect())
            }
        }
    }
}

/// Writes JSON into a place. Unknown and missing fields are errors. Fields with a default get it from `defaults`.
///
/// # Safety
/// `p` must have room for the size of type `t`.
pub unsafe fn from_json(t: &Type, w: &World, j: &J, p: *mut u8, at: &str) -> Result<(), String> {
    unsafe {
        let num = |j: &J| j.as_f64().map(|x| x as f32).ok_or(format!("{at}: expected a number"));
        match t {
            Type::Unit | Type::Never => {}
            Type::Bool => p.cast::<u32>().write_unaligned(u32::from(j.as_bool().ok_or(format!("{at}: expected true or false"))?)),
            Type::Int => p.cast::<i64>().write_unaligned(j.as_i64().ok_or(format!("{at}: expected an integer"))?),
            Type::F32 => p.cast::<f32>().write_unaligned(num(j)?),
            Type::F64 => p.cast::<f64>().write_unaligned(j.as_f64().ok_or(format!("{at}: expected a number"))?),
            Type::V2 | Type::V3 => {
                let a = j.as_array().filter(|a| a.len() == t.parts()).ok_or(format!("{at}: expected {} numbers", t.parts()))?;
                for (k, x) in a.iter().enumerate() {
                    p.cast::<f32>().add(k).write_unaligned(num(x)?);
                }
            }
            Type::Str => p.cast::<i64>().write_unaligned(word(j.as_str().ok_or(format!("{at}: expected a string"))?)),
            Type::List(e) => {
                let a = j.as_array().ok_or(format!("{at}: expected a list"))?;
                let s = size(e, &w.shapes);
                let q = alloc((a.len() * s) as i64);
                for (i, x) in a.iter().enumerate() {
                    from_json(e, w, x, q.add(i * s), &format!("{at}[{i}]"))?;
                }
                p.cast::<List>().write_unaligned(List { ptr: q, len: a.len() as i64, cap: a.len() as i64 });
            }
            Type::Opt(e) => {
                p.cast::<u32>().write_unaligned(u32::from(!j.is_null()));
                if !j.is_null() {
                    from_json(e, w, j, p.add(4), at)?;
                }
            }
            Type::Tuple(v) => {
                let a = j.as_array().filter(|a| a.len() == v.len()).ok_or(format!("{at}: expected {} items", v.len()))?;
                let mut o = 0;
                for (k, (e, x)) in v.iter().zip(a).enumerate() {
                    from_json(e, w, x, p.add(o), &format!("{at}.{k}"))?;
                    o += size(e, &w.shapes);
                }
            }
            Type::Shape(i) => {
                let s = &w.shapes[*i];
                let a = j.as_object().ok_or(format!("{at}: expected {}", s.name))?;
                if let Some(k) = a.keys().find(|k| !s.fields.iter().any(|f| f.0 == **k)) {
                    return Err(format!("{at}: `{}` has no field `{k}`", s.name));
                }
                let mut o = 0;
                for ((n, e), d) in s.fields.iter().zip(&s.defaults) {
                    let place = format!("{at}.{n}");
                    match (a.get(n), d) {
                        (Some(x), _) => from_json(e, w, x, p.add(o), &place)?,
                        (None, Some(d)) => from_json(e, w, &plain(d, s).ok_or(format!("{place}: the default cannot be read"))?, p.add(o), &place)?,
                        (None, None) => return Err(format!("{place}: missing")),
                    }
                    o += size(e, &w.shapes);
                }
            }
        }
        Ok(())
    }
}

/// Reads the default of a shape as JSON, only when it is a literal.
pub fn plain(e: &crate::syntax::Expr, s: &Shape) -> Option<J> {
    use crate::syntax::Kind;
    Some(match &e.kind {
        Kind::Int(x) => J::from(*x),
        Kind::Float(_, x) => J::from(*x),
        Kind::Bool(x) => J::from(*x),
        Kind::Str(x) => J::from(x.clone()),
        Kind::None => J::Null,
        Kind::List(v) => J::Array(v.iter().map(|e| plain(e, s)).collect::<Option<_>>()?),
        _ => return None,
    })
}
