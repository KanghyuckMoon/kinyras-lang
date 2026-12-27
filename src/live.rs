//! Changed source inside a running Rust program: `kin rust .. -- live=names` exports values with a door each, and [`swap`] compiles
//! the source as it is now and puts its machine code behind those doors.
//!
//! The Rust side keeps what it has loaded (scenes, textures, ray structures) and calls the same functions as before. Only the types at
//! the border are fixed until the next build: `swap` compares them and says which one differs.
use crate::memo::Mode;
use crate::run::{Loaded, Source, load_with};
use crate::rt::{Outside, World};
use crate::store::Store;
use crate::rust_out::{hosts, signature};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Runs an outside value of the Rust program: the places of its arguments and of its answer
pub type Host = unsafe fn(&[*const u8], *mut u8);

/// The module `live` of an exported file
#[derive(Clone, Copy)]
pub struct Doors {
    pub doors: &'static [AtomicUsize],
    pub entries: &'static [(&'static str, &'static str)],
    pub hosts: &'static [(&'static str, &'static str, Host)],
}

/// From now on the entries run this source. `all`: the doors of every exported file of the program; `files` are the sources of all of them. On an error the values that ran before stay.
///
/// A failure inside machine code cannot return to its caller. It parks that thread, or ends the program where the thread has no
/// `rt::listen`: a program that wants to go on listens in every thread that calls entries.
pub fn swap(files: Vec<Source>, all: &[Doors]) -> Result<Loaded, String> {
    let p = crate::run::parse(&files)?;
    for (n, was) in all.iter().flat_map(|d| d.entries.iter().copied().chain(d.hosts.iter().map(|h| (h.0, h.1)))) {
        let k = *p.index.get(n).ok_or(format!("`{n}` is gone, and the Rust program calls it: put it back, or export and build again"))?;
        let now = signature(&p, k);
        if now != was {
            return Err(format!("the types of `{n}` changed, so the Rust program must be exported and built again\n  was: {was}\n  now: {now}"));
        }
    }
    for k in hosts(&p) {
        let n = &p.funcs[k].name;
        if !all.iter().flat_map(|d| d.hosts).any(|h| h.0 == n) {
            return Err(format!("`{n}` comes from outside, and the Rust program does not have it: export and build again"));
        }
    }
    let host: Vec<(&str, Outside)> = all.iter().flat_map(|d| d.hosts).map(|&(n, _, f)| (n, Arc::new(move |_: &World, a: &[*const u8], out: *mut u8| { unsafe { f(a, out) }; Ok(()) }) as Outside)).collect();
    let l = load_with(files, &host, Mode::Off, 0, Store::memory().into())?;
    let mut to = Vec::new();
    for (n, _) in all.iter().flat_map(|d| d.entries) {
        to.push(l.image.door(l.program.index[*n]).map_err(|e| e.what)?);
    }
    for (door, k) in all.iter().flat_map(|d| d.doors).zip(to) {
        door.store(k, Ordering::Release);
    }
    Ok(l)
}

/// The entries run the exported Rust again
pub fn back(all: &[Doors]) {
    all.iter().flat_map(|d| d.doors).for_each(|x| x.store(0, Ordering::Release));
}
