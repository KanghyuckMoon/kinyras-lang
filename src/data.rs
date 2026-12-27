//! Between values and JSON. Used to exchange values with the host program and to show them.
use crate::rt::{self, List, World, alloc, put_text, size, text};
use crate::tir::{Keyed, Shape, Small, Type};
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
            Type::Ref(_) | Type::Arc(_) => unreachable!("erased before machine code"),
            Type::Shape(i) if w.shapes[*i].json() => crate::serial::loose(t, w, p),
            Type::Bool => J::Bool(p.read() != 0),
            Type::Int => J::from(p.cast::<i64>().read_unaligned()),
            Type::Small(s) => J::from(s.wrap(i64::from(p.cast::<u32>().read_unaligned()))),
            Type::F32 => f(0),
            Type::F64 => J::from(p.cast::<f64>().read_unaligned()),
            Type::V2 => J::Array(vec![f(0), f(1)]),
            Type::V3 => J::Array(vec![f(0), f(1), f(2)]),
            Type::Str => J::String(text(p).into()),
            // JSON has only strings as keys
            Type::Map(k, v) if **k == Type::Str && **v != Type::Unit => {
                let (x, s) = (p.cast::<List>().read_unaligned(), rt::LIST + size(v, &w.shapes));
                J::Object((0..x.len as usize).map(|i| (text(x.ptr.add(i * s)).to_string(), to_json(v, w, x.ptr.add(i * s + rt::LIST)))).collect())
            }
            Type::Map(..) => to_json(&Type::List(Box::new(t.pair())), w, p),
            Type::List(e) => {
                let x = p.cast::<List>().read_unaligned();
                let s = size(e, &w.shapes);
                J::Array((0..x.len as usize).map(|i| to_json(e, w, x.ptr.add(i * s))).collect())
            }
            Type::Array(e, n) => {
                let s = size(e, &w.shapes);
                J::Array((0..*n).map(|i| to_json(e, w, p.add(i * s))).collect())
            }
            Type::Opt(e) => if p.read() == 0 { J::Null } else { to_json(e, w, p.add(4)) },
            Type::Tuple(v) => {
                let mut o = 0;
                J::Array(v.iter().map(|e| { let j = to_json(e, w, p.add(o)); o += size(e, &w.shapes); j }).collect())
            }
            // as serde writes an enum: "Name", { "Name": value }, { "Name": [..] } or { "Name": { .. } }
            Type::Shape(i) if !w.shapes[*i].choice.is_empty() => {
                let s = &w.shapes[*i];
                let a = &s.choice[p.cast::<i64>().read_unaligned() as usize];
                let at = |k: usize| s.fields[..k].iter().map(|f| size(&f.1, &w.shapes)).sum::<usize>();
                let mut v: Vec<(String, J)> = a.fields.clone().map(|k| (s.short(k).to_string(), to_json(&s.fields[k].1, w, p.add(at(k))))).collect();
                let inside = match (a.tuple, v.len()) {
                    (false, 0) => return J::String(a.name.clone()),
                    (true, 1) => v.remove(0).1,
                    (true, _) => J::Array(v.into_iter().map(|x| x.1).collect()),
                    _ => J::Object(v.into_iter().collect()),
                };
                J::Object([(a.name.clone(), inside)].into_iter().collect())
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
            Type::Ref(_) | Type::Arc(_) => unreachable!("erased before machine code"),
            Type::Shape(i) if w.shapes[*i].json() => crate::serial::loosen(j, t, w, p),
            Type::Bool => p.cast::<u32>().write_unaligned(u32::from(j.as_bool().ok_or(format!("{at}: expected true or false"))?)),
            Type::Int => p.cast::<i64>().write_unaligned(j.as_i64().ok_or(format!("{at}: expected an integer"))?),
            Type::Small(s) => {
                let x = j.as_i64().filter(|x| s.wrap(*x) == *x).ok_or(format!("{at}: expected an integer that fits in {}", s.name()))?;
                put_small(*s, x, p);
            }
            Type::F32 => p.cast::<f32>().write_unaligned(num(j)?),
            Type::F64 => p.cast::<f64>().write_unaligned(j.as_f64().ok_or(format!("{at}: expected a number"))?),
            Type::V2 | Type::V3 => {
                let a = j.as_array().filter(|a| a.len() == t.parts()).ok_or(format!("{at}: expected {} numbers", t.parts()))?;
                for (k, x) in a.iter().enumerate() {
                    p.cast::<f32>().add(k).write_unaligned(num(x)?);
                }
            }
            Type::Str => put_text(j.as_str().ok_or(format!("{at}: expected a string"))?, p),
            Type::Map(..) => {
                let list = match j {
                    J::Object(m) => &J::Array(m.iter().map(|(k, v)| J::Array(vec![J::from(k.clone()), v.clone()])).collect()),
                    j => j,
                };
                from_json(&Type::List(Box::new(t.pair())), w, list, p, at)?;
                rt::keyed(Keyed::Of as i64, t, [p].as_ptr(), p);
            }
            Type::List(e) => {
                let a = j.as_array().ok_or(format!("{at}: expected a list"))?;
                let s = size(e, &w.shapes);
                let q = alloc((a.len() * s) as i64);
                for (i, x) in a.iter().enumerate() {
                    from_json(e, w, x, q.add(i * s), &format!("{at}[{i}]"))?;
                }
                p.cast::<List>().write_unaligned(List::new(q, a.len() as i64, a.len() as i64));
            }
            Type::Array(e, n) => {
                let a = j.as_array().filter(|a| a.len() == *n).ok_or(format!("{at}: expected {n} items"))?;
                let s = size(e, &w.shapes);
                for (i, x) in a.iter().enumerate() {
                    from_json(e, w, x, p.add(i * s), &format!("{at}[{i}]"))?;
                }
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
            Type::Shape(i) if !w.shapes[*i].choice.is_empty() => {
                let s = &w.shapes[*i];
                let (name, inside) = match j {
                    J::String(n) => (n, &J::Null),
                    J::Object(m) if m.len() == 1 => m.iter().next().unwrap(),
                    _ => return Err(format!("{at}: expected an alternative of {}", s.name)),
                };
                let tag = s.choice.iter().position(|a| a.name == *name).ok_or(format!("{at}: `{}` has no alternative `{name}`", s.name))?;
                let a = &s.choice[tag];
                std::ptr::write_bytes(p, 0, size(t, &w.shapes));
                p.cast::<i64>().write_unaligned(tag as i64);
                let mut o = 0;
                for (k, (_, e)) in s.fields.iter().enumerate() {
                    if a.fields.contains(&k) {
                        let (n, place) = (k - a.fields.start, format!("{at}.{}", s.fields[k].0));
                        let x = match (a.tuple, a.fields.len()) {
                            (true, 1) => Some(inside),
                            (true, m) => inside.as_array().filter(|v| v.len() == m).map(|v| &v[n]),
                            _ => inside.get(s.short(k)),
                        };
                        from_json(e, w, x.ok_or(format!("{place}: missing"))?, p.add(o), &place)?;
                    }
                    o += size(e, &w.shapes);
                }
                if let (false, Some(m)) = (a.tuple, inside.as_object()) {
                    if let Some(x) = m.keys().find(|x| !a.fields.clone().any(|k| s.short(k) == x.as_str())) {
                        return Err(format!("{at}: `{name}` has no field `{x}`"));
                    }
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

/// Writes a small integer as machine code does: its bits, filled up with zeros
unsafe fn put_small(s: Small, x: i64, p: *mut u8) {
    let bits = if s == Small::I32 { x as i32 as u32 } else { x as u32 };
    unsafe { p.cast::<u32>().write_unaligned(bits) }
}

/// Reads the default of a shape as JSON, only when it is a literal.
pub fn plain(e: &crate::syntax::Expr, s: &Shape) -> Option<J> {
    use crate::syntax::Kind;
    Some(match &e.kind {
        Kind::Int(x) => J::from(*x),
        Kind::Float(_, x) => J::from(*x),
        Kind::Bool(x) => J::from(*x),
        Kind::Str(x) => J::from(x.clone()),
        Kind::Neg(a) => match &a.kind {
            Kind::Int(x) => J::from(-x),
            Kind::Float(_, x) => J::from(-x),
            _ => return None,
        },
        Kind::None => J::Null,
        Kind::Call(f, v, _) if f == "map" || f == "set" => plain(v.first()?, s)?,
        Kind::Tuple(v) => J::Array(v.iter().map(|e| plain(e, s)).collect::<Option<_>>()?),
        Kind::List(v) => J::Array(v.iter().map(|e| plain(e, s)).collect::<Option<_>>()?),
        _ => return None,
    })
}
