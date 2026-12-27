//! What the converter knows about JSON without a shape and about shapes that borrow. The test compares every function.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub name: String,
    pub old: Value,
    #[serde(default)]
    pub new: Option<Value>,
}
pub struct Item {
    pub name: String,
    pub sizes: Vec<f32>,
}
pub struct Look<'a> {
    pub who: &'a str,
    pub sizes: &'a [f32],
    pub near: Option<&'a Item>,
    pub notes: BTreeMap<&'a str, &'a Value>,
}
pub enum Found<'a> {
    Nothing,
    One(&'a Item),
    Many { all: Vec<&'a Item>, most: f32 },
}

pub fn title(v: &Value) -> &str {
    v["title"].as_str().unwrap_or("none")
}
pub fn sizes(v: &Value) -> Vec<f64> {
    v.get("sizes").and_then(|v| v.as_array()).map(|v| v.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default()
}
pub fn first(v: Option<Value>) -> Option<Vec<f64>> {
    let a = v?;
    let b = a.get("sizes")?.as_array()?.clone();
    Some(vec![b.first().and_then(Value::as_f64)?, a["n"].as_f64()?])
}
pub fn kind(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => format!("bool {b}"),
        Value::String(s) => s.clone(),
        Value::Array(a) => format!("{} items", a.len()),
        Value::Object(m) => format!("{} keys", m.len()),
        Value::Number(_) => "number".into(),
    }
}
pub fn asked(v: &Value, key: &str, at: usize) -> (bool, bool, bool, Option<i64>, Option<bool>) {
    (v[key].is_null(), v.get(at).is_some(), v.is_object(), v[key].as_i64(), v[key][at].as_bool())
}
pub fn doc(name: &str, n: usize, xs: &[f32], more: Option<Value>) -> Value {
    json!({ "name": name, "n": n, "half": n as f64 / 2.0, "xs": xs, "more": more, "in": { "a": [1, -2, null, true, "x"], "none": {} } })
}
pub fn table(names: &[String]) -> Value {
    let mut m = Map::new();
    for (i, n) in names.iter().enumerate() {
        m.insert(n.clone(), json!(i));
    }
    Value::Object(m)
}
pub fn wrapped(s: &str, n: i64) -> Vec<Value> {
    vec![Value::String(s.to_string()), Value::from(n), Value::from(s), Value::Null, Value::Array(vec![json!(n), json!([s, n])])]
}
pub fn note(s: &str) -> Result<Note, serde_json::Error> {
    serde_json::from_str::<Note>(s)
}
pub fn again(n: &Note) -> Result<Note, String> {
    let v = serde_json::to_value(n).map_err(|e| e.to_string())?;
    serde_json::from_value(v).map_err(|e| e.to_string())
}
pub fn text(v: &Value) -> String {
    v.to_string()
}

pub fn look<'a>(items: &'a [Item], i: usize, notes: &'a BTreeMap<String, Value>) -> Look<'a> {
    Look { who: &items[i].name, sizes: &items[i].sizes, near: items.get(i + 1), notes: notes.iter().map(|(k, v)| (k.as_str(), v)).collect() }
}
pub fn total(l: &Look) -> f32 {
    l.sizes.iter().sum::<f32>() + l.near.map_or(0.0, |n| n.sizes.len() as f32) + l.notes.len() as f32
}
pub fn found<'a>(items: &'a [Item], name: &str) -> Found<'a> {
    let v: Vec<&Item> = items.iter().filter(|i| i.name.starts_with(name)).collect();
    match v.len() {
        0 => Found::Nothing,
        1 => Found::One(v[0]),
        _ => {
            let most = v.iter().flat_map(|i| &i.sizes).fold(0.0f32, |a, b| a.max(*b));
            Found::Many { all: v, most }
        }
    }
}
impl<'a> Look<'a> {
    pub fn longest(&self) -> &'a str {
        match self.near {
            Some(n) if n.name.len() > self.who.len() => &n.name,
            _ => self.who,
        }
    }
    pub fn has(&self, key: &str) -> bool {
        self.notes.contains_key(key)
    }
}
impl Found<'_> {
    pub fn count(&self) -> usize {
        match self {
            Found::Nothing => 0,
            Found::One(_) => 1,
            Found::Many { all, .. } => all.len(),
        }
    }
}

#[test]
fn runs() {
    let odd = json!({ "title": "t", "sizes": [1, 2.5, "x", 1e300], "n": -3, "list": [true, false] });
    let some = [odd.clone(), json!(null), json!(true), json!("é\n"), json!([]), json!([1, [2]]), json!(0.1), json!(u64::MAX), json!({})];
    for v in &some {
        let _ = (title(v), sizes(v), first(Some(v.clone())), kind(v), text(v));
        for k in ["n", "title", "list", "none"] {
            asked(v, k, 0);
            asked(v, k, 1);
        }
        doc("a", 3, &[0.5, 0.1], Some(v.clone()));
        let n = Note { name: "n".into(), old: v.clone(), new: None };
        let _ = again(&n);
        let _ = note(&serde_json::to_string(&n).unwrap());
    }
    doc("", 0, &[], None);
    table(&["b".into(), "a".into(), "b".into()]);
    wrapped("q\"", -5);
    let _ = (note("{"), note("{\"name\": 3}"), note("{\"name\": \"a\"}"));
    let items = [Item { name: "ab".into(), sizes: vec![1.0, 2.5] }, Item { name: "abc".into(), sizes: vec![] }, Item { name: "c".into(), sizes: vec![3.0] }];
    let notes: BTreeMap<String, Value> = [("k".to_string(), odd)].into_iter().collect();
    for i in 0..3 {
        let l = look(&items, i, &notes);
        let _ = (total(&l), l.longest(), l.has("k"), l.has("q"));
    }
    for n in ["", "c", "z", "ab"] {
        found(&items, n).count();
    }
}
