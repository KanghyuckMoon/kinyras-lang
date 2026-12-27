//! The exported Slang says what the exported Rust says. The second test runs it, with a Slang compiler named by `SLANGC`
//! (`path/to/slangc`) and `c++`; without `SLANGC` it only writes the files.
use kinyras::{run, rust_out, slang_out};
use std::process::Command;

const SOURCE: &str = r#"
value Hit { at: v3, far: f32, lit: bool, }
value Lamp { pos: v3, power: f32, }
value lamp(k: int) -> Lamp { Lamp { pos: [f32(k), f32(2 * k), 1.0], power: 3.0 + f32(k) } }
value kind(x: int) -> f32 { let y = { if x > 3 { return 9.0; } x * 2 }; f32(y) }
value seen(p: v3, k: int) -> Hit? {
    if k % 3 == 0 { return None; }
    var h = Hit { at: p, far: length(p), lit: k > 4 };
    h.at.y += 1.0;
    Some(Hit { far: h.far * 0.5, ..h })
}
value put(v: &mut v3, by: f32) { v.x += by; if by > 2.0 { return; } v[1] = by; }
value light(p: v3, n: int) -> (v3, f32) {
    var sum = [0.0, 0.0, 0.0];
    var most = 0.0;
    let add = |c, w| { sum = sum + c * w; most = max(most, w); };
    for i in 0..n {
        let Some(h) = seen(p, i) else { continue; };
        let l = lamp(i);
        let d = l.pos - h.at;
        if h.lit && dot(d, d) > 90.0 { break; }
        add(d, l.power / (1.0 + dot(d, d)) + h.far);
    }
    var k = 0;
    while k < 5 { k += 2; if k == 4 { most += kind(k); } }
    put(&mut sum, most);
    (sum, most + powi(p.x, 3) + round(p.y) + clamp(p.z, 0.0, 1.0) + sum.x % 2.0)
}
value first(n: int) -> int { for i in 0..9 { for k in 0..i { if i * k > n { return i * 10 + k; } } } -1 }
value Paint { Clear, Grey(f32), Mix { a: v3, b: v3, by: f32 }, }
value paint(i: int) -> Paint { if i % 3 == 0 { Paint::Clear } else if i % 3 == 1 { Paint::Grey(f32(i)) } else { Paint::Mix { a: [1.0, 2.0, 3.0], b: [f32(i), 0.0, 0.5], by: 0.25 } } }
value shade(p: Paint) -> f32 {
    match p {
        Paint::Clear => 1.0,
        Paint::Grey(x) if x > 5.0 => 5.0,
        Paint::Grey(x) => x * 0.5,
        Paint::Mix { a, b, by } => dot(lerp(a, b, by), a),
    }
}
value Probe { at: [v3; 4], far: [f32; 4] = [1.0; 4], }
value WEIGHTS -> [f32; 4] { [0.1, 0.2, 0.3, 0.4] }
value mix(x: u32) -> u32 { var h = x; h = bit_xor(h, shr(h, 16)); h *= 0x7feb352d; h = bit_xor(h, shl(h, 5)); reverse_bits(h) + 4000000000 }
value turned(a: &mut [i32; 3], by: i32) { for mut x in a { x = shr(x * by, 3) - 2; } a[1] += 1; }
value four(i: int) -> f32 {
    let p = Probe { at: [for k in 0..4 { [f32(k), f32(i), 1.0] }] };
    var far = p.far;
    far[i % 4] = 0.5;
    var t: [i32; 3] = [-5, 7, i32(i)];
    turned(&mut t, 3);
    let h = mix(u32(i));
    let unit = from_bits(bit_or(shr(h, 9), 0x3f800000)) - 1.0;
    var s = unit + f32(t[0] + t[1] * 2 + t[2]) + if h / 3 > 1000000000 { 0.25 } else { 0.0 } + f32(h % 7);
    for (k, a) in enumerate(p.at) { s += length(a) * WEIGHTS[k] * far[k]; }
    s
}
value twist(a: [[f32; 4]; 3], z: &mut any) { for j in 0..len(z) { var s: [f32; 4] = a[j % 3]; for unroll c in 0..4 { s[c] += a[(j + 1) % 3][c] * f32(j); } z[j] = s; } }
value blocks(x: f32) -> f32 {
    var a: [[f32; 4]; 3] = [[x; 4]; 3];
    a[1] = [x * 0.5, 1.0, x - 2.0, 0.25];
    var y: [[f32; 4]; 5] = [[0.0; 4]; 5];
    var kept: [[f32; 4]; 5] = [[0.5; 4]; 5];
    twist(a, &mut y);
    for j in 1..5 { kept[j] = y[j - 1]; }
    y[4][2] + y[3][0] * kept[0][1] + kept[4][3]
}
value cell(i: int, part: int) -> f32 {
    let x = f32(i);
    let (v, w) = light([1.5 - x * 0.25, x - 2.5, x * 0.125], i);
    if part == 5 { four(i) + blocks(x) } else if part < 3 { v[part] } else if part == 3 { w } else { f32(first(i * 3) + int(x / 2.0) - i / 3) + signum(2.5 - x) + shade(paint(i)) }
}
"#;

fn program(text: &str) -> kinyras::check::Program {
    let std = run::Source { name: "std.kin".into(), text: run::STD.into() };
    run::parse(&[std, run::Source { name: "a.kin".into(), text: text.into() }]).unwrap()
}

#[test]
fn what_a_shader_cannot_do_is_refused() {
    for (text, say) in [
        ("value f(xs: [int]) -> int { len(xs) }", "K050"),
        ("value f(x: f64) -> f64 { x }", "K050"),
        ("value f(x: int) -> str { \"a\" }", "K050"),
        ("value f(x: u8) -> u8 { x }", "K050"),
        ("value f(x: [u16; 2]) -> int { int(x[0]) }", "K050"),
        ("value f(x: [int; 2]) -> int { sum(for y in x[..] { y }) }", "K050"),
    ] {
        let e = slang_out::export(&program(text), &["f"], "").expect_err(text);
        assert!(e.contains(say) && e.contains("`f`"), "{text}: {e}");
    }
    assert!(slang_out::export(&program(SOURCE), &["nothing"], "").unwrap_err().contains("`nothing`"));
}

#[test]
fn the_shader_owns_what_is_outside() {
    let text = "value Room { outside: int } value far(r: Room, x: f32) -> f32 { x } way far.host outside; value f(r: Room, x: f32) -> f32 { far(r, x) + 1.0 } value unused(x: f32) -> f32 { x }";
    let s = slang_out::export(&program(text), &["f"], "k_").unwrap();
    assert!(s.contains("// float k_far(k_Room") && s.contains("float k_f(k_Room") && !s.contains("struct k_Room") && !s.contains("unused"), "{s}");
}

#[test]
fn an_array_that_is_written_whole_is_not_filled_first() {
    let s = slang_out::export(&program(SOURCE), &["blocks"], "k_").unwrap();
    let made = |name: &str| s.lines().find(|l| l.contains("> ") && l.contains(&format!(" {name}_"))).unwrap().contains('=');
    assert!(!made("y") && made("kept"), "{s}");
    assert_eq!(s.matches("[unroll]").count(), 1, "{s}");
    // read in the loop, only partly written, or left early
    for body in ["for j in 0..4 { y[j] = y[j] + x; }", "for j in 0..3 { y[j] = x; }", "for j in 0..4 { if x > 1.0 { break; } y[j] = x; }", "for j in 0..4 { y[j] = x; y[0] += x; }"] {
        let s = slang_out::export(&program(&format!("value f(x: f32) -> f32 {{ var y: [f32; 4] = [0.0; 4]; {body} y[3] }}")), &["f"], "k_").unwrap();
        assert!(!s.contains("y_1;\n    for"), "{body}: {s}");
    }
}

#[test]
fn clamp_is_one_step() {
    let text = "value f(a: v3, k: int, m: f32) -> f32 { let c = clamp(a.x * 2.0, 0.0, 1.0); var s = clamp(c + a.y, m, 2.0); if a.z > 0.0 { s += f32(clamp(k, 1, 8)); } s }
        value g(x: f32, y: f32) -> f32 { if x < 0.0 { 0.0 } else if y > 1.0 { 1.0 } else { x } }";
    let s = slang_out::export(&program(text), &["f", "g"], "k_").unwrap();
    assert!(s.matches("clamp(").count() == 3 && s.matches(" ? ").count() == 2, "{s}");
}

#[test]
fn slang_and_rust_give_the_same_bits() {
    let p = program(SOURCE);
    let dir = std::env::temp_dir().join(format!("kin-slang-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = |n: &str| dir.join(n);
    let slang = slang_out::export(&p, &["cell"], "k_").unwrap();
    std::fs::write(at("a.slang"), format!("{slang}\n[DllExport] __extern_cpp float cell(int i, int part) {{ return k_cell(i, part); }}\n")).unwrap();
    let rust = rust_out::export(&p, false, false);
    std::fs::write(at("a.rs"), format!("{rust}\nfn main() {{ for i in 0..24 {{ for part in 0..6 {{ println!(\"{{:08x}}\", cell(i, part).to_bits()); }} }} }}\n")).unwrap();
    let Ok(slangc) = std::env::var("SLANGC") else { return drop(std::fs::remove_dir_all(&dir)) };
    std::fs::write(at("main.cpp"), "#include \"a.cpp\"\n#include <cstdio>\n#include <cstring>\nint main() { for (int i = 0; i < 24; i++) for (int part = 0; part < 6; part++) { float x = cell(i, part); unsigned u; std::memcpy(&u, &x, 4); std::printf(\"%08x\\n\", u); } }\n").unwrap();
    let go = |c: &mut Command| {
        let o = c.current_dir(&dir).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    let include = std::path::Path::new(&slangc).ancestors().nth(2).unwrap().join("include");
    go(Command::new(&slangc).args(["a.slang", "-target", "cpp", "-o", "a.cpp"]));
    go(Command::new("c++").arg("-I").arg(include).args(["-ffp-contract=off", "-O1", "-w", "-o", "shader", "main.cpp"]));
    go(Command::new("rustc").args(["--edition", "2024", "-O", "-A", "warnings", "-o", "rust", "a.rs"]));
    assert_eq!(go(&mut Command::new(at("shader"))), go(&mut Command::new(at("rust"))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_shader_for_a_page() {
    let glsl = |text: &str, live: &[&str]| slang_out::glsl(&run::parse_plain(&[run::Source { name: "std.kin".into(), text: run::STD.into() }, run::Source { name: "a.kin".into(), text: text.into() }]).unwrap(), "pixel", live, "k_");
    let text = "value WIDE -> f32 { 0.5 }
        value DEEP -> f32 { 2.0 }
        value Dot { at: v2, extra: f32?, }
        value dots -> [Dot] { [for i in 0..7 { Dot { at: [f32(i), 0.0], extra: None } }] }
        value side(d: v3) -> v3 { norm_or(d, [0.0, 1.0, 0.0]) }
        value pixel(x: f32, y: f32) -> v3 {
            let steps = |a| { for j in 0..3 { for k in 0..5 { if f32(k + j) > a { return f32(k); } } } 0.7 };
            var s = WIDE * DEEP + steps(x);
            for d in dots { if d.at.x > x { s += d.extra ?? 1.0; } }
            var r = rng(int(x) * 73856093, 3);
            side([s, rand(&mut r), x % 2.0])
        }";
    let g = glsl(text, &["WIDE"]).unwrap();
    let names: Vec<&str> = g.given.iter().map(|x| x.1.as_str()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    for s in ["uniform float k_WIDE;", "const float k_DEEP = 2.0;", "uniform usampler2D k_dots;", "kin_at_k_Dot(k_dots, ", "= true;\n", "kin_mul(kin_wide(int(x_0)), uvec2(73856093u, 0u))", "kin_fmod(x_0, 2.0)"] {
        assert!(g.text.contains(s), "{s}\n{}", g.text);
    }
    // GLSL has none of these, and reads from top to bottom
    for s in ["float3", "break b_", "Kin_opt<", "static", "lerp"] {
        assert!(!g.text.contains(s), "{s}\n{}", g.text);
    }
    assert!(g.text.find("vec3 k_side(").unwrap() < g.text.find("vec3 k_pixel(").unwrap());
    let e = glsl("value pixel(x: f32, y: f32) -> v3 { var v = [x]; push(&mut v, y); [v[0], v[1], 0.0] }", &[]).err().unwrap();
    assert!(e.contains("K050") && e.contains("`pixel`"), "{e}");
}
