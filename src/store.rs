//! The store: texts of values (named by content), records of steps, and the calls that made outside things. Kept in a folder or only in memory.
//!
//! At the end of a run, what is new is written as one file. When there are many files, only what this run used is kept and gathered into one.
//! A file is renamed into place after it is complete, so a half-written one is never seen. On reading, hashes are computed again and damaged texts count as missing.
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use xxhash_rust::xxh3::xxh3_128;

pub fn hash(b: &[u8]) -> u128 {
    xxh3_128(b)
}
/// The record of a step: the steps it called (hash of the name, arguments, result) and its result
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub calls: Vec<(u128, u128, u128)>,
    pub out: u128,
}
/// How many records are kept per key. Undoing an edit makes the earlier record match again
const KEEP: usize = 8;
const PACKS: usize = 24;
const BYTES: u64 = 256 << 20;

#[derive(Clone)]
struct Bytes {
    all: Arc<Vec<u8>>,
    from: usize,
    to: usize,
}
impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.all[self.from..self.to]
    }
}
#[derive(Default)]
struct In {
    blobs: HashMap<u128, Bytes>,
    /// Big lists that the text refers to by hash only
    parts: HashMap<u128, Vec<u128>>,
    entries: HashMap<u128, Vec<Arc<Entry>>>,
    outs: HashMap<u128, (u128, u128)>,
    new_blobs: Vec<u128>,
    new_entries: Vec<(u128, Arc<Entry>)>,
    new_outs: Vec<u128>,
    used: Vec<(u128, Arc<Entry>)>,
}
pub struct Store {
    dir: Option<PathBuf>,
    packs: Vec<PathBuf>,
    bytes: u64,
    v: Mutex<In>,
}

fn u(b: &[u8], at: &mut usize) -> Option<u128> {
    let x = u128::from_le_bytes(b.get(*at..*at + 16)?.try_into().unwrap());
    *at += 16;
    Some(x)
}

impl Store {
    pub fn memory() -> Store {
        Store { dir: None, packs: Vec::new(), bytes: 0, v: Mutex::default() }
    }
    pub fn open(dir: &Path) -> io::Result<Store> {
        std::fs::create_dir_all(dir)?;
        let mut packs: Vec<PathBuf> = std::fs::read_dir(dir)?.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "pack")).collect();
        packs.sort();
        let mut v = In::default();
        let mut bytes = 0;
        for p in &packs {
            // another run may have just gathered and removed this file
            let Ok(b) = std::fs::read(p) else { continue };
            bytes += b.len() as u64;
            v.take(Arc::new(b));
        }
        Ok(Store { dir: Some(dir.into()), packs, bytes, v: Mutex::new(v) })
    }
    pub fn put(&self, b: Vec<u8>) -> u128 {
        let h = hash(&b);
        let mut v = self.v.lock().unwrap();
        if !v.blobs.contains_key(&h) {
            let to = b.len();
            v.blobs.insert(h, Bytes { all: Arc::new(b), from: 0, to });
            v.new_blobs.push(h);
        }
        h
    }
    /// Texts of big lists stored apart
    pub fn put_parts(&self, b: Vec<u8>, parts: Vec<u128>) -> u128 {
        let h = self.put(b);
        if !parts.is_empty() {
            self.v.lock().unwrap().parts.entry(h).or_insert(parts);
        }
        h
    }
    pub fn has(&self, h: u128) -> bool {
        let v = self.v.lock().unwrap();
        v.blobs.contains_key(&h) && v.parts.get(&h).is_none_or(|p| p.iter().all(|x| v.blobs.contains_key(x)))
    }
    pub fn blob(&self, h: u128) -> Option<impl std::ops::Deref<Target = [u8]> + use<>> {
        self.v.lock().unwrap().blobs.get(&h).cloned()
    }
    pub fn entries(&self, key: u128) -> Vec<Arc<Entry>> {
        self.v.lock().unwrap().entries.get(&key).map_or(Vec::new(), |v| v.iter().rev().cloned().collect())
    }
    pub fn add(&self, key: u128, e: Entry) {
        let e = Arc::new(e);
        let mut v = self.v.lock().unwrap();
        v.push(key, e.clone());
        v.new_entries.push((key, e.clone()));
        v.used.push((key, e));
    }
    pub fn touch(&self, key: u128, e: &Arc<Entry>) {
        self.v.lock().unwrap().used.push((key, e.clone()));
    }
    pub fn made_by(&self, call: u128) -> Option<(u128, u128)> {
        self.v.lock().unwrap().outs.get(&call).copied()
    }
    pub fn set_made_by(&self, call: u128, by: (u128, u128)) {
        let mut v = self.v.lock().unwrap();
        if v.outs.insert(call, by).is_none() {
            v.new_outs.push(call);
        }
    }
    /// For a program that stays open and loads one source after another: keeps only what was used since the last time, if there is more than `most` bytes
    pub fn tidy(&self, most: usize) {
        let mut g = self.v.lock().unwrap();
        let v = &mut *g;
        if v.blobs.values().map(|b| b.to - b.from).sum::<usize>() < most {
            return;
        }
        let used = std::mem::take(&mut v.used);
        let mut keep: HashSet<u128> = used.iter().flat_map(|(_, e)| std::iter::once(e.out).chain(e.calls.iter().flat_map(|c| [c.1, c.2]))).collect();
        let more: Vec<u128> = keep.iter().filter_map(|h| v.parts.get(h)).flatten().copied().collect();
        keep.extend(more);
        v.blobs.retain(|h, _| keep.contains(h));
        v.parts.retain(|h, _| keep.contains(h));
        v.entries.clear();
        for (k, e) in used {
            v.push(k, e);
        }
        (v.new_blobs, v.new_entries) = (Vec::new(), Vec::new());
    }
    /// Writes what is new. If the files are many or large, gathers only what this run used into one
    pub fn save(&self) -> io::Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let v = self.v.lock().unwrap();
        if v.new_blobs.is_empty() && v.new_entries.is_empty() && v.new_outs.is_empty() {
            return Ok(());
        }
        let new: HashSet<u128> = v.new_blobs.iter().copied().collect();
        let gather = self.packs.len() >= PACKS || self.bytes > BYTES;
        let mut o = Vec::new();
        let mut blob = |h: &u128, b: &[u8]| {
            o.push(0u8);
            o.extend((b.len() as u64).to_le_bytes());
            o.extend(h.to_le_bytes());
            o.extend(b);
        };
        let mut kept = None;
        if gather {
            let mut keep: HashSet<u128> = v.outs.values().map(|x| x.1).collect();
            v.used.iter().for_each(|(_, e)| { keep.insert(e.out); e.calls.iter().for_each(|c| { keep.insert(c.1); keep.insert(c.2); }); });
            let more: Vec<u128> = keep.iter().filter_map(|h| v.parts.get(h)).flatten().copied().collect();
            keep.extend(more);
            kept = Some(keep.clone());
            keep.iter().filter_map(|h| Some((h, v.blobs.get(h)?))).for_each(|(h, b)| blob(h, b));
        } else {
            v.new_blobs.iter().for_each(|h| blob(h, &v.blobs[h]));
        }
        for (key, e) in if gather { &v.used } else { &v.new_entries } {
            let mut b = Vec::with_capacity(32 + 48 * e.calls.len());
            for x in [*key, e.out].into_iter().chain(e.calls.iter().flat_map(|c| [c.0, c.1, c.2])) {
                b.extend(x.to_le_bytes());
            }
            record(1, &b, &mut o);
        }
        for (k, by) in v.outs.iter().filter(|x| gather || v.new_outs.contains(x.0)) {
            let b: Vec<u8> = [*k, by.0, by.1].iter().flat_map(|x| x.to_le_bytes()).collect();
            record(2, &b, &mut o);
        }
        for (h, p) in v.parts.iter().filter(|x| kept.as_ref().map_or_else(|| new.contains(x.0), |k| k.contains(x.0))) {
            let b: Vec<u8> = std::iter::once(h).chain(p).flat_map(|x| x.to_le_bytes()).collect();
            record(3, &b, &mut o);
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
        let name = format!("{now:032}-{}", std::process::id());
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, &o)?;
        std::fs::rename(&tmp, dir.join(format!("{name}.pack")))?;
        if gather {
            for p in &self.packs {
                let _ = std::fs::remove_file(p);
            }
        }
        Ok(())
    }
}
fn record(kind: u8, b: &[u8], o: &mut Vec<u8>) {
    o.push(kind);
    o.extend((b.len() as u64).to_le_bytes());
    o.extend(hash(b).to_le_bytes());
    o.extend(b);
}
impl In {
    fn push(&mut self, key: u128, e: Arc<Entry>) {
        let v = self.entries.entry(key).or_default();
        // the same record moves to the newest place
        v.retain(|x| **x != *e);
        if v.len() == KEEP {
            v.remove(0);
        }
        v.push(e);
    }
    fn take(&mut self, all: Arc<Vec<u8>>) {
        let mut at = 0;
        while let Some(kind) = all.get(at).copied() {
            let Some(head) = all.get(at + 1..at + 25) else { return };
            let n = u64::from_le_bytes(head[..8].try_into().unwrap()) as usize;
            let h = u128::from_le_bytes(head[8..].try_into().unwrap());
            let from = at + 25;
            let Some(b) = from.checked_add(n).and_then(|to| all.get(from..to)) else { return };
            at = from + n;
            if hash(b) != h {
                return;
            }
            let mut i = 0;
            match kind {
                0 => { self.blobs.insert(h, Bytes { all: all.clone(), from, to: at }); }
                1 => {
                    let (Some(key), Some(out)) = (u(b, &mut i), u(b, &mut i)) else { return };
                    let mut calls = Vec::new();
                    while let (Some(x), Some(y), Some(z)) = (u(b, &mut i), u(b, &mut i), u(b, &mut i)) {
                        calls.push((x, y, z));
                    }
                    self.push(key, Arc::new(Entry { calls, out }));
                }
                2 => if let (Some(k), Some(x), Some(y)) = (u(b, &mut i), u(b, &mut i), u(b, &mut i)) { self.outs.insert(k, (x, y)); },
                3 => {
                    let Some(k) = u(b, &mut i) else { return };
                    self.parts.insert(k, std::iter::from_fn(|| u(b, &mut i)).collect());
                }
                _ => return,
            }
        }
    }
}
