//! A picture that follows its source. Run it, open http://localhost:7878 in a browser, and edit examples/picture.kin or
//! examples/terrain.kin in any editor. Every time you save, the picture is made again:
//!     cargo run --release --example picture
//! With a file name it writes one picture and ends:
//!     cargo run --release --example picture -- picture.bmp
use kinyras::{data, rt, run};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const FILES: [&str; 2] = ["examples/terrain.kin", "examples/picture.kin"];

/// What the browser shows. `number` goes up with every picture or mistake
#[derive(Default)]
struct Shown {
    number: usize,
    words: String,
    image: Vec<u8>,
}

fn main() -> Result<(), String> {
    if let Some(file) = std::env::args().nth(1) {
        let (image, words) = make()?;
        println!("{words}");
        return std::fs::write(&file, image).map_err(|e| format!("{file}: {e}"));
    }
    let shown = Arc::new(Mutex::new(Shown::default()));
    let door = TcpListener::bind("127.0.0.1:7878").map_err(|e| format!("port 7878: {e}"))?;
    println!("open http://localhost:7878 and edit {}", FILES.join(" or "));
    let see = shown.clone();
    std::thread::spawn(move || door.incoming().flatten().for_each(|s| { let _ = answer(s, &see); }));

    let mut last = None;
    loop {
        let now = FILES.map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok());
        if last != Some(now) {
            let first = last.replace(now).is_none();
            let made = make();
            // from the moment the editor saved
            let since = now.iter().flatten().max().and_then(|t| SystemTime::now().duration_since(*t).ok()).filter(|_| !first);
            let mut s = shown.lock().unwrap();
            s.number += 1;
            match made {
                Ok((image, words)) => {
                    s.image = image;
                    s.words = since.map_or(words.clone(), |d| format!("{words}, shown {} ms after saving", d.as_millis()));
                }
                // the picture before stays
                Err(e) => s.words = e,
            }
            println!("{}", s.words);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Computes `picture`. What did not change comes from the last run
fn make() -> Result<(Vec<u8>, String), String> {
    let start = Instant::now();
    let l = run::load(run::sources(&FILES.map(String::from))?, &[])?;
    let k = *l.program.index.get("picture").ok_or("there is no value named `picture`")?;
    let t = l.program.funcs[k].ret.clone();
    let rows = l.call(k, Vec::new(), move |p| unsafe { data::to_json(&t, rt::world(), p) })?;
    l.memo.store.save().map_err(|e| format!("could not write the store: {e}"))?;
    let rows: Vec<Vec<u32>> = serde_json::from_value(rows).map_err(|e| format!("`picture` must give rows of colours: {e}"))?;
    Ok((bmp(&rows), format!("{} steps run, {} skipped as unchanged, {} ms", l.memo.ran.load(Relaxed), l.memo.kept_as_is.load(Relaxed), start.elapsed().as_millis())))
}

/// An uncompressed picture file, which every browser can read
fn bmp(rows: &[Vec<u32>]) -> Vec<u8> {
    let (w, h) = (rows.first().map_or(0, Vec::len), rows.len());
    let mut v = b"BM".to_vec();
    // size of the file, nothing, where the colours start; size of this head, width, height from the top, planes and bits, then defaults
    for x in [54 + 4 * w * h, 0, 54, 40, w] { v.extend((x as u32).to_le_bytes()); }
    v.extend((-(h as i32)).to_le_bytes());
    for x in [1u32 | 32 << 16, 0, 0, 0, 0, 0, 0] { v.extend(x.to_le_bytes()); }
    for c in rows.iter().flatten() { v.extend(c.to_le_bytes()); }
    v
}

const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>Kinyras</title>
<style>body{margin:0;background:#121826;color:#F6F1E7;font:16px/1.5 system-ui}img{display:block;width:100%;max-width:1280px;margin:auto}pre{max-width:1280px;margin:12px auto;padding:0 12px;white-space:pre-wrap}</style>
<img id=i><pre id=w></pre><script>
let had = 0;
async function look() {
  try {
    const t = await (await fetch("/words")).text(), at = t.indexOf("\n"), n = +t.slice(0, at);
    if (n != had) { had = n; w.textContent = t.slice(at + 1); i.src = "/image?" + n; }
  } catch (e) { w.textContent = "the program has ended"; }
  setTimeout(look, 40);
}
look();
</script>"#;

fn answer(mut s: TcpStream, shown: &Mutex<Shown>) -> std::io::Result<()> {
    let mut line = String::new();
    let mut from = BufReader::new(s.try_clone()?);
    from.read_line(&mut line)?;
    // the rest of the question is read, or some systems drop the answer
    let mut more = String::new();
    while from.read_line(&mut more)? > 2 { more.clear(); }
    let (kind, body) = {
        let x = shown.lock().unwrap();
        match line.split(' ').nth(1).unwrap_or("") {
            p if p.starts_with("/image") => ("image/bmp", x.image.clone()),
            "/words" => ("text/plain; charset=utf-8", format!("{}\n{}", x.number, x.words).into_bytes()),
            _ => ("text/html", PAGE.into()),
        }
    };
    write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    s.write_all(&body)
}
