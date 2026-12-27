use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Empty,
    Number(String),
    Far { line: usize, what: String },
}
impl From<std::num::ParseIntError> for Why {
    fn from(e: std::num::ParseIntError) -> Why {
        Why::Number(e.to_string())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub at: BTreeMap<String, f32>,
    pub tags: Vec<String>,
}

// ---- strings ----

pub fn told(n: i32, x: f32, s: &str, b: bool) -> String {
    let wide = 9;
    format!("{n:>5}|{x:.3}|{s:<wide$}|{b}|{:08.2}|{0:?}|{1:x}|{{}}", x as f64, 255u8)
        .replace("c", "k")
}
pub fn parts(s: &str) -> Vec<String> {
    let mut out: Vec<String> = s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    out.sort();
    out.dedup();
    out
}
pub fn title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, w) in s.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        for (k, c) in w.chars().enumerate() {
            if k == 0 && c.is_ascii_lowercase() { out.push(c.to_ascii_uppercase()) } else { out.push(c) }
        }
    }
    out
}
pub fn kind(c: char) -> u32 {
    match c {
        'a'..='f' => 1,
        '0'..='9' => c as u32 - '0' as u32,
        ' ' | '\t' => 2,
        _ if c.is_alphabetic() => 3,
        _ => 4,
    }
}
pub fn kinds(s: &str) -> Vec<u32> {
    s.chars().map(kind).collect()
}
pub fn ends(s: &str) -> (bool, bool, Option<usize>, Option<usize>, usize) {
    (s.starts_with("ab"), s.ends_with('c'), s.find("b"), s.rfind('b'), s.len())
}
pub fn halves(s: &str) -> Option<(String, String)> {
    let (a, b) = s.split_once('=')?;
    Some((a.trim().to_owned(), b.trim().to_owned()))
}
pub fn bare(s: &str) -> String {
    let s = s.strip_prefix("--").unwrap_or(s);
    s.trim_end_matches('/').trim_start_matches("x").to_lowercase()
}
pub fn list(v: &[f32]) -> String {
    let words: Vec<String> = v.iter().map(|x| format!("{x:.2}")).collect();
    format!("[{}]", words.join(", "))
}
pub fn written(v: &[(String, i32)]) -> String {
    let mut o = String::new();
    for (n, k) in v {
        write!(o, "{n}={k};").unwrap();
        writeln!(o, " {:>4}", k * 2).unwrap();
        let _ = write!(&mut o, "-");
    }
    o += "end";
    o
}
pub fn hash(s: &str) -> u32 {
    let mut h = 2166136261u32;
    for b in s.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    for b in s.as_bytes() {
        h = h.wrapping_add(*b as u32);
    }
    h
}
pub fn reversed(s: &str) -> String {
    let v: Vec<char> = s.chars().collect();
    let mut o = String::new();
    let mut i = v.len();
    while i > 0 {
        i -= 1;
        o.push(v[i]);
    }
    o
}
pub fn shout(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_uppercase()).collect()
}
pub fn cut(s: &str) -> String {
    if s.len() > 3 && s.is_ascii() { format!("{}..{}", &s[..2], &s[s.len() - 1..]) } else { s.to_string() }
}

// ---- maps ----

pub fn counted(v: &[String]) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for w in v {
        *m.entry(w.clone()).or_insert(0) += 1;
    }
    m
}
pub fn grouped(v: &[i32], by: i32) -> Vec<(i32, Vec<i32>)> {
    let mut m: HashMap<i32, Vec<i32>> = HashMap::new();
    for x in v {
        m.entry(x.rem_euclid(by)).or_default().push(*x);
    }
    let mut out: Vec<(i32, Vec<i32>)> = m.into_iter().collect();
    out.sort_by_key(|x| x.0);
    out
}
pub fn swept(m: &mut BTreeMap<u32, f32>, low: f32) -> usize {
    let before = m.len();
    m.retain(|_, v| *v >= low);
    for v in m.values_mut() {
        *v *= 2.0;
    }
    for (k, v) in m.iter_mut() {
        *v += *k as f32;
    }
    if let Some(v) = m.get_mut(&3) {
        *v = -1.0;
    }
    m.insert(1000, 5.0);
    before - m.len().min(before)
}
pub fn asked(m: &BTreeMap<u32, f32>, k: u32) -> f32 {
    let a = m.get(&k).copied().unwrap_or(-1.0);
    let b = if let Some(x) = m.get(&(k + 1)) { *x } else { 0.5 };
    let c = if m.contains_key(&k) { m[&k] } else { 0.0 };
    a + b * c + m.values().sum::<f32>() + m.keys().map(|k| *k as f32).fold(0.0, f32::max)
}
pub fn both(a: &[u32], b: &[u32]) -> Vec<u32> {
    let s: BTreeSet<u32> = a.iter().copied().collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for x in b {
        if s.contains(x) && seen.insert(*x) {
            out.push(*x);
        }
    }
    let rest: BTreeSet<u32> = b.iter().copied().filter(|x| !s.contains(x)).collect();
    out.extend(rest.iter());
    out
}
pub fn turned(m: &BTreeMap<String, u32>) -> BTreeMap<u32, String> {
    m.iter().map(|(k, v)| (*v, k.clone())).collect()
}
pub fn firsts(m: &BTreeMap<String, u32>) -> Option<(String, u32)> {
    let (k, v) = m.iter().next()?;
    Some((k.clone(), *v))
}
pub fn gone(m: &mut BTreeMap<String, u32>, k: &str) -> Option<u32> {
    let r = m.remove(k);
    if r.is_none() {
        m.clear();
    }
    r
}
pub fn last(v: &mut Vec<Row>, tag: &str) -> bool {
    if let Some(r) = v.last_mut() {
        r.tags.push(tag.to_string());
    }
    if let Some(r) = v.iter_mut().find(|r| r.name == tag) {
        r.at.insert("found".into(), 1.0);
        return true;
    }
    false
}

// ---- reasons ----

pub fn number(s: &str) -> Result<i64, String> {
    s.trim().parse::<i64>().map_err(|e| format!("{s:?}: {e}"))
}
pub fn total(s: &str) -> Result<i64, String> {
    let mut t = 0;
    for p in s.split(',') {
        t += number(p)?;
    }
    Ok(t)
}
pub fn strict(v: &[String], most: usize) -> Result<usize, Why> {
    if v.is_empty() {
        return Err(Why::Empty);
    }
    let mut t = 0usize;
    for (line, s) in v.iter().enumerate() {
        let k: usize = s.parse::<usize>()?;
        if k > most {
            return Err(Why::Far { line, what: format!("{k} > {most}") });
        }
        t += k;
    }
    Ok(t)
}
pub fn check(s: &str) -> Result<(), String> {
    if s.contains("..") {
        return Err("two dots".into());
    }
    number(s).map(|_| ())
}
pub fn checks(v: &[String]) -> Result<(), String> {
    for s in v {
        check(s)?;
    }
    Ok(())
}
pub fn all(v: &[String]) -> Result<Vec<f32>, String> {
    v.iter().map(|s| s.parse::<f32>().map_err(|e| e.to_string())).collect()
}
pub fn some(v: &[String]) -> Option<Vec<i64>> {
    v.iter().map(|s| number(s).ok()).collect()
}
pub fn or(s: &str) -> (i64, bool, String) {
    let r = number(s);
    let bad = r.is_err();
    let said = match &r {
        Ok(x) => x.to_string(),
        Err(e) => e.clone(),
    };
    (r.unwrap_or(-7), bad, said)
}
pub fn row(s: &str) -> Result<Row, Why> {
    let (name, rest) = s.split_once(':').ok_or(Why::Empty)?;
    let mut at = BTreeMap::new();
    let mut tags = vec![];
    for p in rest.split(' ').filter(|p| !p.is_empty()) {
        match p.split_once('=') {
            Some((k, v)) => {
                let x: f32 = v.parse().map_err(|_| Why::Number(v.to_string()))?;
                at.insert(k.to_string(), x);
            }
            None => tags.push(p.to_string()),
        }
    }
    Ok(Row { name: name.trim().to_string(), at, tags })
}
pub fn known(m: &BTreeMap<String, u32>, k: &str) -> Result<u32, String> {
    let v = m.get(k).ok_or_else(|| format!("no {k}"))?;
    if *v == 0 { Err(format!("{k} is nothing")) } else { Ok(*v) }
}
/// The default changes something, and only where nothing is there yet
pub fn middles(pairs: &[(u32, u32)]) -> (Vec<f32>, Vec<u32>) {
    let mut points = vec![0.5f32];
    let mut at: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut out = Vec::new();
    for &(a, b) in pairs {
        let m = *at.entry((a.min(b), a.max(b))).or_insert_with(|| {
            points.push((a + b) as f32 * 0.5);
            points.len() as u32 - 1
        });
        out.push(m);
    }
    (points, out)
}

#[test]
fn runs() {
    middles(&[(1, 2), (2, 1), (3, 4), (1, 2), (4, 3), (0, 0)]);
    let words = |s: &str| s.split('|').map(String::from).collect::<Vec<String>>();
    for s in ["", "ab, b ,,ab,c", "abc", "--xX/a//", "a = 1", "héé wörld é", "k=v=w", "  two  words ", "0123 af\tZ!", "xxabcbc"] {
        let _ = (parts(s), title(s), kinds(s), ends(s), halves(s), bare(s), hash(s), reversed(s), shout(s), cut(s), check(s), or(s), total(s), row(s).is_ok());
        kind(s.chars().next().unwrap_or('~'));
    }
    for s in ["1,2, 3", "4", "-9223372036854775808", "9223372036854775808", "1,,2", "+5", "1..2"] {
        let _ = (total(s), or(s), check(s), number(s));
    }
    told(-3, 2.5, "cat", true);
    told(12345678, f32::MIN_POSITIVE, "long enough é", false);
    list(&[1.0, -0.005, 1e9]);
    list(&[]);
    written(&[("a".into(), 5), ("b\"".into(), -7)]);
    for v in ["1|2|3", "", "4|x", "99", "-1", "1.5|2e3", "nan", "3|-0", "+7|18446744073709551616"] {
        let v = words(v);
        let _ = (strict(&v, 50), strict(&[], 1), checks(&v), all(&v), some(&v), counted(&v));
    }
    let m = counted(&words("b|a|b|c|b|a"));
    let m: BTreeMap<String, u32> = m.into_iter().map(|(k, v)| (k, v as u32 - 1)).collect();
    let _ = (turned(&m), firsts(&m), firsts(&BTreeMap::new()), known(&m, "a"), known(&m, "c"), known(&m, "z"));
    let _ = (gone(&mut m.clone(), "a"), gone(&mut m.clone(), "q"));
    grouped(&[5, -1, 4, 2, 3, -7], 3);
    let mut n: BTreeMap<u32, f32> = [(1, 0.5), (3, 4.0), (9, 2.25), (4000000000, 7.0)].into_iter().collect();
    let _ = (asked(&n, 1), asked(&n, 2), asked(&n, 3));
    swept(&mut n, 1.0);
    both(&[1, 4000000000, 3], &[3, 7, 3, 4000000000, 5]);
    for s in ["lamp: x=1 y=-2.5 warm wall", "no colon", "a: x=y", ":"] {
        let _ = row(s);
    }
    let mut v = vec![row("a: x=1").unwrap(), row("b: q").unwrap()];
    last(&mut v, "a");
    last(&mut v, "zz");
    last(&mut Vec::new(), "a");
    let _ = Why::from("x".parse::<i32>().unwrap_err());
}
