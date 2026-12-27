// Written by Kinyras. Edit the .kin source, not this file.
#![allow(unused_mut, unused_variables, unused_parens, unused_braces, unused_labels, unused_imports, unused_assignments, unreachable_code, dead_code, non_snake_case, clippy::all)]
use std::sync::OnceLock;

fn vadd<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] + b[k]) }
fn vsub<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] - b[k]) }
fn vmul<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] * b[k]) }
fn vdiv<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] / b[k]) }
fn vscale<const N: usize>(a: [f32; N], b: f32) -> [f32; N] { a.map(|x| x * b) }
fn vover<const N: usize>(a: [f32; N], b: f32) -> [f32; N] { a.map(|x| x / b) }
fn vneg<const N: usize>(a: [f32; N]) -> [f32; N] { a.map(|x| -x) }
/// Casts are calls: for a cast of a local, clippy (1.99) walks every local that it was made from, once for each way there, which has no end in a long value
trait KinCast: Copy { fn real(self) -> f32; fn wide(self) -> f64; fn int(self) -> i64; }
macro_rules! cast { ($($t:ty)*) => { $(impl KinCast for $t {
    #[inline(always)] fn real(self) -> f32 { self as f32 }
    #[inline(always)] fn wide(self) -> f64 { self as f64 }
    #[inline(always)] fn int(self) -> i64 { self as i64 }
})* } }
cast!(i64 usize f32 f64);
#[inline(always)] fn kin_truth(x: bool) -> i64 { x as i64 }
#[inline(always)] fn kin_index(i: i64) -> usize { i as usize }
fn sort_keys<T: Clone, N>(v: &mut Vec<T>, keys: Vec<N>, cmp: impl Fn(&N, &N) -> std::cmp::Ordering) {
    let mut ix: Vec<usize> = (0..v.len()).collect();
    ix.sort_by(|a, b| cmp(&keys[*a], &keys[*b]));
    *v = ix.into_iter().map(|i| v[i].clone()).collect();
}
fn rng_next(s: &mut (i64, i64)) -> u32 {
    let old = s.0 as u64;
    s.0 = old.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(s.1 as u64) as i64;
    ((((old >> 18) ^ old) >> 27) as u32).rotate_right((old >> 59) as u32)
}
fn rng_new(seed: i64, stream: i64) -> (i64, i64) {
    let mut s = (0, (stream << 1) | 1);
    rng_next(&mut s);
    s.0 = s.0.wrapping_add(seed);
    rng_next(&mut s);
    s
}
fn rng_rand(s: &mut (i64, i64)) -> f32 { (rng_next(s) >> 8) as f32 / (1u32 << 24) as f32 }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Mode {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "soft_light")]
    SoftLight,
    #[serde(rename = "level")]
    Level(f32),
    #[serde(rename = "pair")]
    Pair(i64, String),
    #[serde(rename = "crate")]
    Box { #[serde(rename = "s")] side: f32, why: Option<String> },
}
impl Mode {
    #[inline(always)] fn kin_tag(&self) -> i64 { match self { Mode::Off { .. } => 0, Mode::SoftLight { .. } => 1, Mode::Level { .. } => 2, Mode::Pair { .. } => 3, Mode::Box { .. } => 4, } }
    #[inline(always)] fn Level__0(&self) -> &f32 { match self { Mode::Level { 0: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Pair__0(&self) -> &i64 { match self { Mode::Pair { 0: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Pair__1(&self) -> &String { match self { Mode::Pair { 1: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Box__side(&self) -> &f32 { match self { Mode::Box { side: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Box__why(&self) -> &Option<String> { match self { Mode::Box { why: x, .. } => x, _ => unreachable!() } }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "kind")]
pub enum Step {
    #[serde(rename = "wait")]
    Wait,
    #[serde(rename = "move")]
    Move { by: [f32; 2], name: Option<String>, mode: Mode },
}
impl Step {
    #[inline(always)] fn kin_tag(&self) -> i64 { match self { Step::Wait { .. } => 0, Step::Move { .. } => 1, } }
    #[inline(always)] fn Move__by(&self) -> &[f32; 2] { match self { Step::Move { by: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Move__name(&self) -> &Option<String> { match self { Step::Move { name: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Move__mode(&self) -> &Mode { match self { Step::Move { mode: x, .. } => x, _ => unreachable!() } }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lamp {
    pub name: String,
    #[serde(default = "Lamp__power__new")]
    pub power: f32,
    #[serde(default = "Lamp__at__new")]
    pub at: [f32; 3],
    #[serde(default = "Lamp__tags__new", skip_serializing_if = "Lamp__tags__same")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
fn Lamp__power__new() -> f32 { Lamp__power().clone() }
fn Lamp__at__new() -> [f32; 3] { Lamp__at().clone() }
fn Lamp__tags__new() -> Vec<String> { Lamp__tags().clone() }
fn Lamp__tags__same(x: &Vec<String>) -> bool { x == Lamp__tags() }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(rename = "lamp", default = "Scene__lamps__new")]
    pub lamps: Vec<Lamp>,
    #[serde(default = "Scene__best__new")]
    pub best: Option<Lamp>,
    #[serde(default = "Scene__seed__new")]
    pub seed: u32,
    #[serde(default = "Scene__gain__new")]
    pub gain: f64,
    #[serde(default = "Scene__size__new")]
    pub size: (i64, String,),
    #[serde(default = "Scene__grid__new")]
    pub grid: [[u8; 2]; 2],
}
fn Scene__lamps__new() -> Vec<Lamp> { Scene__lamps().clone() }
fn Scene__best__new() -> Option<Lamp> { Scene__best().clone() }
fn Scene__seed__new() -> u32 { Scene__seed().clone() }
fn Scene__gain__new() -> f64 { Scene__gain().clone() }
fn Scene__size__new() -> (i64, String,) { Scene__size().clone() }
fn Scene__grid__new() -> [[u8; 2]; 2] { Scene__grid().clone() }

#[derive(Clone, Debug, PartialEq, Copy, serde::Serialize, serde::Deserialize)]
pub struct Loose {
    #[serde(rename = "max-depth", default = "Loose__max_depth__new")]
    pub max_depth: i64,
    #[serde(rename = "on-floor")]
    pub on_floor: bool,
}
fn Loose__max_depth__new() -> i64 { Loose__max_depth().clone() }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kinds {
    #[serde(default = "Kinds__small__new")]
    pub small: Vec<u8>,
    #[serde(default = "Kinds__wide__new")]
    pub wide: Option<(i32, u32, u16,)>,
    #[serde(default = "Kinds__far__new")]
    pub far: i64,
    #[serde(default = "Kinds__real__new")]
    pub real: f64,
    #[serde(default = "Kinds__near__new")]
    pub near: f32,
    #[serde(default = "Kinds__yes__new")]
    pub yes: bool,
    #[serde(default = "Kinds__more__new")]
    pub more: Vec<(String, Option<f32>,)>,
    #[serde(default = "Kinds__nest__new")]
    pub nest: Vec<Option<Vec<i64>>>,
    #[serde(default = "Kinds__m__new", skip_serializing_if = "Kinds__m__same")]
    pub m: [f32; 3],
    #[serde(default = "Kinds__unit__new")]
    pub unit: Mode,
    #[serde(default = "Kinds__by__new", skip_serializing_if = "Kinds__by__same")]
    pub by: std::collections::BTreeMap<String, Vec<i64>>,
    #[serde(default = "Kinds__ids__new", skip_serializing_if = "Kinds__ids__same")]
    pub ids: std::collections::BTreeMap<i64, Mode>,
    #[serde(default = "Kinds__seen__new", skip_serializing_if = "Kinds__seen__same")]
    pub seen: std::collections::BTreeSet<String>,
}
fn Kinds__small__new() -> Vec<u8> { Kinds__small().clone() }
fn Kinds__wide__new() -> Option<(i32, u32, u16,)> { Kinds__wide().clone() }
fn Kinds__far__new() -> i64 { Kinds__far().clone() }
fn Kinds__real__new() -> f64 { Kinds__real().clone() }
fn Kinds__near__new() -> f32 { Kinds__near().clone() }
fn Kinds__yes__new() -> bool { Kinds__yes().clone() }
fn Kinds__more__new() -> Vec<(String, Option<f32>,)> { Kinds__more().clone() }
fn Kinds__nest__new() -> Vec<Option<Vec<i64>>> { Kinds__nest().clone() }
fn Kinds__m__new() -> [f32; 3] { Kinds__m().clone() }
fn Kinds__m__same(x: &[f32; 3]) -> bool { x == Kinds__m() }
fn Kinds__unit__new() -> Mode { Kinds__unit().clone() }
fn Kinds__by__new() -> std::collections::BTreeMap<String, Vec<i64>> { Kinds__by().clone() }
fn Kinds__by__same(x: &std::collections::BTreeMap<String, Vec<i64>>) -> bool { x == Kinds__by() }
fn Kinds__ids__new() -> std::collections::BTreeMap<i64, Mode> { Kinds__ids().clone() }
fn Kinds__ids__same(x: &std::collections::BTreeMap<i64, Mode>) -> bool { x == Kinds__ids() }
fn Kinds__seen__new() -> std::collections::BTreeSet<String> { Kinds__seen().clone() }
fn Kinds__seen__same(x: &std::collections::BTreeSet<String>) -> bool { x == Kinds__seen() }

pub fn dot(a_0: [f32; 3], b_1: [f32; 3]) -> f32 {
    (((a_0[0] * b_1[0]) + (a_0[1] * b_1[1])) + (a_0[2] * b_1[2]))
}

pub fn length(a_0: [f32; 3]) -> f32 {
    (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt()
}

pub fn cross(a_0: [f32; 3], b_1: [f32; 3]) -> [f32; 3] {
    [((a_0[1] * b_1[2]) - (a_0[2] * b_1[1])), ((a_0[2] * b_1[0]) - (a_0[0] * b_1[2])), ((a_0[0] * b_1[1]) - (a_0[1] * b_1[0]))]
}

pub fn norm_or(a_0: [f32; 3], other_1: [f32; 3]) -> [f32; 3] {
    let mut l_2: f32 = (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt();
    (if ((l_2 > 1e-9f32) && l_2.is_finite()) {
        vscale(a_0, (1.0f32 / l_2))
    } else {
        other_1
    })
}

pub fn smoothstep(e0_0: f32, e1_1: f32, x_2: f32) -> f32 {
    let mut t_6: f32 = ({
        let mut x_3: f32 = ((x_2 - e0_0) / (e1_1 - e0_0));
        let mut lo_4: f32 = 0.0f32;
        let mut hi_5: f32 = 1.0f32;
        (if (x_3 < lo_4) {
            lo_4
        } else {
            (if (x_3 > hi_5) {
                hi_5
            } else {
                x_3
            })
        })
    });
    ((t_6 * t_6) * (3.0f32 - (2.0f32 * t_6)))
}

pub fn tangent_part(v_0: [f32; 3], n_1: [f32; 3]) -> [f32; 3] {
    vsub(v_0, vscale(n_1, (((v_0[0] * n_1[0]) + (v_0[1] * n_1[1])) + (v_0[2] * n_1[2]))))
}

pub fn to_radians(x_0: f32) -> f32 {
    (x_0 * (3.1415927f32 / 180.0f32))
}

pub fn to_degrees(x_0: f32) -> f32 {
    (x_0 * 57.29578f32)
}

pub fn scene(text_0: &str) -> Result<Scene, String> {
    toml::from_str::<Scene>(&(*text_0)).map_err(|e| e.to_string())
}

pub fn names(text_0: &str) -> Result<Vec<String>, String> {
    let mut s_4: Scene = ({
        let mut t_1: Result<Scene, String> = toml::from_str::<Scene>(&(*text_0)).map_err(|e| e.to_string());
        (if (t_1.kin_tag() == 0i64) {
            let got_2 = &(*t_1.Ok__0());
            (*got_2).clone()
        } else {
            let why_3 = &(*t_1.Err__0());
            return Result::Err((*why_3).to_string());
        })
    });
    if (KinCast::int(s_4.lamps.len()) == 0i64) {
        return Result::Err("no lamps".to_string());
    };
    Result::Ok(({
        let mut acc_5: Vec<String> = Vec::with_capacity(kin_index((KinCast::int(s_4.lamps.len())).saturating_sub(0i64).max(0)));
        'w1: for i_6 in 0i64..KinCast::int(s_4.lamps.len()) {
            let l_7 = &s_4.lamps[kin_index(i_6)];
            { let v = (*l_7).name.to_string(); acc_5.push(v); };
        }
        acc_5
    }))
}

pub fn power(text_0: &str) -> Result<f32, String> {
    let mut l_4: Lamp = ({
        let mut t_1: Result<Lamp, String> = serde_json::from_str::<Lamp>(&(*text_0)).map_err(|e| e.to_string());
        (if (t_1.kin_tag() == 0i64) {
            let got_2 = &(*t_1.Ok__0());
            (*got_2).clone()
        } else {
            let why_3 = &(*t_1.Err__0());
            return Result::Err((*why_3).to_string());
        })
    });
    let mut t_5: f32 = (l_4.power * 2.0f32);
    Result::Ok(t_5)
}

pub fn why(r_0: &Result<Scene, String>) -> String {
    (if ((*r_0).kin_tag() == 0i64) {
        String::new()
    } else {
        let w_1 = &(*(*r_0).Err__0());
        (*w_1).to_string()
    })
}

pub fn lamp(name_0: &str) -> Lamp {
    Lamp { name: (*name_0).to_string(), power: 1.5f32, at: [0.0f32, 1.0f32, 0.0f32], tags: vec![], note: None }
}

pub fn told(kind_0: i64, text_1: &str) -> Result<String, String> {
    if (kind_0 == 0i64) {
        let mut x_5: Scene = ({
            let mut t_2: Result<Scene, String> = toml::from_str::<Scene>(&(*text_1)).map_err(|e| e.to_string());
            (if (t_2.kin_tag() == 0i64) {
                let got_3 = &(*t_2.Ok__0());
                (*got_3).clone()
            } else {
                let why_4 = &(*t_2.Err__0());
                return Result::Err((*why_4).to_string());
            })
        });
        return toml::to_string(&x_5).map_err(|e| e.to_string());
    };
    if (kind_0 == 1i64) {
        let mut x_9: Run = ({
            let mut t_6: Result<Run, String> = toml::from_str::<Run>(&(*text_1)).map_err(|e| e.to_string());
            (if (t_6.kin_tag() == 0i64) {
                let got_7 = &(*t_6.Ok__0());
                (*got_7).clone()
            } else {
                let why_8 = &(*t_6.Err__0());
                return Result::Err((*why_8).to_string());
            })
        });
        return toml::to_string(&x_9).map_err(|e| e.to_string());
    };
    if (kind_0 == 2i64) {
        let mut x_13: Kinds = ({
            let mut t_10: Result<Kinds, String> = toml::from_str::<Kinds>(&(*text_1)).map_err(|e| e.to_string());
            (if (t_10.kin_tag() == 0i64) {
                let got_11 = &(*t_10.Ok__0());
                (*got_11).clone()
            } else {
                let why_12 = &(*t_10.Err__0());
                return Result::Err((*why_12).to_string());
            })
        });
        return toml::to_string(&x_13).map_err(|e| e.to_string());
    };
    if (kind_0 == 3i64) {
        let mut x_17: Scene = ({
            let mut t_14: Result<Scene, String> = serde_json::from_str::<Scene>(&(*text_1)).map_err(|e| e.to_string());
            (if (t_14.kin_tag() == 0i64) {
                let got_15 = &(*t_14.Ok__0());
                (*got_15).clone()
            } else {
                let why_16 = &(*t_14.Err__0());
                return Result::Err((*why_16).to_string());
            })
        });
        return Result::Ok(serde_json::to_string_pretty(&x_17).unwrap());
    };
    if (kind_0 == 4i64) {
        let mut x_21: Run = ({
            let mut t_18: Result<Run, String> = serde_json::from_str::<Run>(&(*text_1)).map_err(|e| e.to_string());
            (if (t_18.kin_tag() == 0i64) {
                let got_19 = &(*t_18.Ok__0());
                (*got_19).clone()
            } else {
                let why_20 = &(*t_18.Err__0());
                return Result::Err((*why_20).to_string());
            })
        });
        return Result::Ok(serde_json::to_string(&x_21).unwrap());
    };
    if (kind_0 == 5i64) {
        let mut x_25: Kinds = ({
            let mut t_22: Result<Kinds, String> = serde_json::from_str::<Kinds>(&(*text_1)).map_err(|e| e.to_string());
            (if (t_22.kin_tag() == 0i64) {
                let got_23 = &(*t_22.Ok__0());
                (*got_23).clone()
            } else {
                let why_24 = &(*t_22.Err__0());
                return Result::Err((*why_24).to_string());
            })
        });
        return Result::Ok(serde_json::to_string(&x_25).unwrap());
    };
    if (kind_0 == 6i64) {
        let mut x_29: Vec<Mode> = ({
            let mut t_26: Result<Vec<Mode>, String> = serde_json::from_str::<Vec<Mode>>(&(*text_1)).map_err(|e| e.to_string());
            (if (t_26.kin_tag() == 0i64) {
                let got_27 = &(*t_26.Ok__0());
                (*got_27).to_vec()
            } else {
                let why_28 = &(*t_26.Err__0());
                return Result::Err((*why_28).to_string());
            })
        });
        return Result::Ok(serde_json::to_string_pretty(&x_29).unwrap());
    };
    let mut x_33: Loose = ({
        let mut t_30: Result<Loose, String> = serde_json::from_str::<Loose>(&(*text_1)).map_err(|e| e.to_string());
        (if (t_30.kin_tag() == 0i64) {
            let got_31 = &(*t_30.Ok__0());
            (*got_31).clone()
        } else {
            let why_32 = &(*t_30.Err__0());
            return Result::Err((*why_32).to_string());
        })
    });
    Result::Ok(serde_json::to_string(&x_33).unwrap())
}

pub fn told_all(kind_0: i64, texts_1: &[String]) -> Vec<String> {
    let mut acc_2: Vec<String> = Vec::with_capacity(kin_index((KinCast::int((*texts_1).len())).saturating_sub(0i64).max(0)));
    'w2: for i_3 in 0i64..KinCast::int((*texts_1).len()) {
        let t_4 = &(*texts_1)[kin_index(i_3)];
        { let v = ({
            let mut t_5: Result<String, String> = told(kind_0, &(*t_4));
            (if (t_5.kin_tag() == 0i64) {
                let x_6 = &(*t_5.Ok__0());
                (*x_6).to_string()
            } else {
                let why_7 = &(*t_5.Err__0());
                (*why_7).to_string()
            })
        }); acc_2.push(v); };
    }
    acc_2
}

#[test]
fn toml_goes_there_and_back() {
    let mut text_0: String = "type = \"room\"\nseed = 9\n\n[[lamp]]\nname = \"b\"\npower = 0.1\n\n[[lamp]]\nname = \"a\"\ntags = [\"x\", \"y\"]\n".to_string();
    let mut t_1: Result<Scene, String> = toml::from_str::<Scene>(&text_0).map_err(|e| e.to_string());
    (if (t_1.kin_tag() == 0i64) {
    } else {
        assert!(false, " text={:?}", text_0.to_string());
        return;
    });
    let s_2 = &(*t_1.Ok__0());
    assert!(((((((*s_2).seed == 9u32) && (KinCast::int((*s_2).lamps.len()) == 2i64)) && ((*s_2).lamps[kin_index(0i64)].power == 0.1f32)) && ((*s_2).lamps[kin_index(1i64)].power == 1.5f32)) && ((*s_2).lamps[kin_index(1i64)].tags == (vec!["x".to_string(), "y".to_string()]))), " left={:?} left={:?} left={:?} left={:?} text={:?}", (*s_2).seed, KinCast::int((*s_2).lamps.len()), (*s_2).lamps[kin_index(0i64)].power, (*s_2).lamps[kin_index(1i64)].power, text_0.to_string());
    assert!((((((!(*s_2).lamps[kin_index(1i64)].note.is_some()) && (!(*s_2).best.is_some())) && ((*s_2).gain == (0.1f64))) && ((*s_2).size.1[..] == (*"m")[..])) && ((*s_2).grid[kin_index(1i64)][kin_index(0i64)] == 3u8)), " left={:?} right={:?} left={:?} left={:?} text={:?}", (*s_2).gain, (0.1f64), (*s_2).size.1.to_string(), (*s_2).grid[kin_index(1i64)][kin_index(0i64)], text_0.to_string());
    let mut t_3: Result<String, String> = toml::to_string(&(*s_2)).map_err(|e| e.to_string());
    (if (t_3.kin_tag() == 0i64) {
    } else {
        assert!(false, " text={:?}", text_0.to_string());
        return;
    });
    let out_4 = &(*t_3.Ok__0());
    assert!(((*out_4)[..] == (*"type = \"room\"\nseed = 9\ngain = 0.1\nsize = [3, \"m\"]\ngrid = [[1, 2], [3, 4]]\n\n[[lamp]]\nname = \"b\"\npower = 0.10000000149011612\nat = [0.0, 1.0, 0.0]\n\n[[lamp]]\nname = \"a\"\npower = 1.5\nat = [0.0, 1.0, 0.0]\ntags = [\"x\", \"y\"]\n")[..]), " out={:?} text={:?}", (*out_4).to_string(), text_0.to_string());
    assert!(((toml::from_str::<Scene>(&(*out_4)).map_err(|e| e.to_string())) == (Result::Ok((*s_2).clone()))), " out={:?} text={:?}", (*out_4).to_string(), text_0.to_string());
    assert!(((names(&text_0)) == (Result::Ok(vec!["b".to_string(), "a".to_string()]))), " out={:?} text={:?}", (*out_4).to_string(), text_0.to_string());
    assert!(((names("type = \"room\"")) == (Result::Err("no lamps".to_string()))), " out={:?} text={:?}", (*out_4).to_string(), text_0.to_string());
}

#[test]
fn json_is_short_and_exact() {
    let mut l_2: Lamp = ({
        let mut t_1: Lamp = ({
            let mut name_0: String = "é".to_string();
            Lamp { name: name_0, power: 1.5f32, at: [0.0f32, 1.0f32, 0.0f32], tags: vec![], note: None }
        });
        Lamp { name: t_1.name.to_string(), power: 0.1f32, at: t_1.at, tags: vec!["q\"\n".to_string()], note: t_1.note.clone() }
    });
    assert!(((serde_json::to_string(&l_2).unwrap())[..] == (*"{\"name\":\"é\",\"power\":0.1,\"at\":[0.0,1.0,0.0],\"tags\":[\"q\\\"\\n\"]}")[..]), "");
    assert!(((serde_json::to_string(&(({
        let mut name_3: String = "a".to_string();
        Lamp { name: name_3, power: 1.5f32, at: [0.0f32, 1.0f32, 0.0f32], tags: vec![], note: None }
    }))).unwrap())[..] == (*"{\"name\":\"a\",\"power\":1.5,\"at\":[0.0,1.0,0.0]}")[..]), "");
    assert!((((serde_json::to_string(&(vec![1i64, 2i64])).unwrap())[..] == (*"[1,2]")[..]) && ((serde_json::to_string(&((1i64, "a".to_string(), 2.5f32,))).unwrap())[..] == (*"[1,\"a\",2.5]")[..])), "");
    assert!(((serde_json::to_string_pretty(&(({
        let mut t_4: bool = true;
        Loose { max_depth: 4i64, on_floor: t_4 }
    }))).unwrap())[..] == (*"{\n  \"max-depth\": 4,\n  \"on-floor\": true\n}")[..]), "");
    let mut back_5: Result<Lamp, String> = serde_json::from_str::<Lamp>(&(serde_json::to_string(&l_2).unwrap())).map_err(|e| e.to_string());
    assert!((back_5 == (Result::Ok(l_2.clone()))), "");
    assert!(((('b2: {
        let mut text_6: String = "{\"name\": \"a\", \"power\": 2}".to_string();
        let mut l_10: Lamp = ({
            let mut t_7: Result<Lamp, String> = serde_json::from_str::<Lamp>(&text_6).map_err(|e| e.to_string());
            (if (t_7.kin_tag() == 0i64) {
                let got_8 = &(*t_7.Ok__0());
                (*got_8).clone()
            } else {
                let why_9 = &(*t_7.Err__0());
                break 'b2 Result::Err((*why_9).to_string());
            })
        });
        let mut t_11: f32 = (l_10.power * 2.0f32);
        Result::Ok(t_11)
    })) == (Result::Ok(4.0f32))), "");
    let mut v_12: Result<Vec<(String, Option<f32>,)>, String> = serde_json::from_str::<Vec<(String, Option<f32>,)>>("[[\"a\", null], [\"b\", 2]]").map_err(|e| e.to_string());
    assert!((v_12 == (Result::Ok(vec![("a".to_string(), None,), ("b".to_string(), Some(2.0f32),)]))), "");
}

#[test]
fn what_is_wrong_is_said() {
    assert!(((({
        let mut r_1: Result<Scene, String> = ({
            let mut text_0: String = "type = 3".to_string();
            toml::from_str::<Scene>(&text_0).map_err(|e| e.to_string())
        });
        (if (r_1.kin_tag() == 0i64) {
            String::new()
        } else {
            let w_2 = &(*r_1.Err__0());
            (*w_2).to_string()
        })
    }))[..] == (*"TOML parse error at line 1, column 8\n  |\n1 | type = 3\n  |        ^\ninvalid type: integer `3`, expected a string\n")[..]), "");
    assert!(((({
        let mut r_4: Result<Scene, String> = ({
            let mut text_3: String = "type = \"a\"\nsead = 3".to_string();
            toml::from_str::<Scene>(&text_3).map_err(|e| e.to_string())
        });
        (if (r_4.kin_tag() == 0i64) {
            String::new()
        } else {
            let w_5 = &(*r_4.Err__0());
            (*w_5).to_string()
        })
    }))[..] == (*"TOML parse error at line 2, column 1\n  |\n2 | sead = 3\n  | ^^^^\nunknown field `sead`, expected one of `type`, `lamp`, `best`, `seed`, `gain`, `size`, `grid`\n")[..]), "");
    assert!(((('b4: {
        let mut text_6: String = "{\"power\": 2}".to_string();
        let mut l_10: Lamp = ({
            let mut t_7: Result<Lamp, String> = serde_json::from_str::<Lamp>(&text_6).map_err(|e| e.to_string());
            (if (t_7.kin_tag() == 0i64) {
                let got_8 = &(*t_7.Ok__0());
                (*got_8).clone()
            } else {
                let why_9 = &(*t_7.Err__0());
                break 'b4 Result::Err((*why_9).to_string());
            })
        });
        let mut t_11: f32 = (l_10.power * 2.0f32);
        Result::Ok(t_11)
    })) == (Result::Err("missing field `name` at line 1 column 12".to_string()))), "");
    assert!(((('b5: {
        let mut text_12: String = "{\"name\": \"a\", \"name\": \"b\"}".to_string();
        let mut l_16: Lamp = ({
            let mut t_13: Result<Lamp, String> = serde_json::from_str::<Lamp>(&text_12).map_err(|e| e.to_string());
            (if (t_13.kin_tag() == 0i64) {
                let got_14 = &(*t_13.Ok__0());
                (*got_14).clone()
            } else {
                let why_15 = &(*t_13.Err__0());
                break 'b5 Result::Err((*why_15).to_string());
            })
        });
        let mut t_17: f32 = (l_16.power * 2.0f32);
        Result::Ok(t_17)
    })) == (Result::Err("duplicate field `name` at line 1 column 20".to_string()))), "");
    assert!(((('b6: {
        let mut text_18: String = "{\"name\": \"a\"} x".to_string();
        let mut l_22: Lamp = ({
            let mut t_19: Result<Lamp, String> = serde_json::from_str::<Lamp>(&text_18).map_err(|e| e.to_string());
            (if (t_19.kin_tag() == 0i64) {
                let got_20 = &(*t_19.Ok__0());
                (*got_20).clone()
            } else {
                let why_21 = &(*t_19.Err__0());
                break 'b6 Result::Err((*why_21).to_string());
            })
        });
        let mut t_23: f32 = (l_22.power * 2.0f32);
        Result::Ok(t_23)
    })) == (Result::Err("trailing characters at line 1 column 15".to_string()))), "");
    assert!(((('b7: {
        let mut text_24: String = "[]".to_string();
        let mut l_28: Lamp = ({
            let mut t_25: Result<Lamp, String> = serde_json::from_str::<Lamp>(&text_24).map_err(|e| e.to_string());
            (if (t_25.kin_tag() == 0i64) {
                let got_26 = &(*t_25.Ok__0());
                (*got_26).clone()
            } else {
                let why_27 = &(*t_25.Err__0());
                break 'b7 Result::Err((*why_27).to_string());
            })
        });
        let mut t_29: f32 = (l_28.power * 2.0f32);
        Result::Ok(t_29)
    })) == (Result::Err("invalid length 0, expected struct Lamp with 5 elements at line 1 column 2".to_string()))), "");
    assert!(((('b8: {
        let mut text_30: String = "[\"a\", 2]".to_string();
        let mut l_34: Lamp = ({
            let mut t_31: Result<Lamp, String> = serde_json::from_str::<Lamp>(&text_30).map_err(|e| e.to_string());
            (if (t_31.kin_tag() == 0i64) {
                let got_32 = &(*t_31.Ok__0());
                (*got_32).clone()
            } else {
                let why_33 = &(*t_31.Err__0());
                break 'b8 Result::Err((*why_33).to_string());
            })
        });
        let mut t_35: f32 = (l_34.power * 2.0f32);
        Result::Ok(t_35)
    })) == (Result::Err("invalid length 4, expected struct Lamp with 5 elements at line 1 column 8".to_string()))), "");
    assert!(((('b9: {
        let mut text_36: String = "[\"a\", 1.5, [0, 0, 0], [], null]".to_string();
        let mut l_40: Lamp = ({
            let mut t_37: Result<Lamp, String> = serde_json::from_str::<Lamp>(&text_36).map_err(|e| e.to_string());
            (if (t_37.kin_tag() == 0i64) {
                let got_38 = &(*t_37.Ok__0());
                (*got_38).clone()
            } else {
                let why_39 = &(*t_37.Err__0());
                break 'b9 Result::Err((*why_39).to_string());
            })
        });
        let mut t_41: f32 = (l_40.power * 2.0f32);
        Result::Ok(t_41)
    })) == (Result::Ok(3.0f32))), "");
    let mut m_42: Result<Mode, String> = serde_json::from_str::<Mode>("\"on\"").map_err(|e| e.to_string());
    assert!((m_42 == (Result::Err("unknown variant `on`, expected one of `off`, `soft_light`, `level`, `pair`, `crate` at line 1 column 4".to_string()))), "");
    let mut n_43: Result<Mode, String> = serde_json::from_str::<Mode>("{\"pair\": [1]}").map_err(|e| e.to_string());
    assert!((n_43 == (Result::Err("invalid length 1, expected tuple variant Mode::Pair with 2 elements at line 1 column 12".to_string()))), "");
    let mut u_44: Result<Vec<u8>, String> = serde_json::from_str::<Vec<u8>>("[1, 256]").map_err(|e| e.to_string());
    assert!((u_44 == (Result::Err("invalid value: integer `256`, expected u8 at line 1 column 7".to_string()))), "");
    let mut o_45: Result<Loose, String> = serde_json::from_str::<Loose>("{\"on-floor\": true, \"other\": [1, {}]}").map_err(|e| e.to_string());
    assert!((o_45 == (Result::Ok(({
        let mut t_46: bool = true;
        Loose { max_depth: 4i64, on_floor: t_46 }
    })))), "");
}

#[test]
fn choices_in_files() {
    let mut all_0: Vec<Mode> = vec![Mode::Off, Mode::SoftLight, Mode::Level(0.5f32), Mode::Pair(1i64, "a".to_string()), Mode::Box { side: 2.0f32, why: None }];
    let mut text_1: String = serde_json::to_string(&all_0).unwrap();
    assert!((text_1[..] == (*"[\"off\",\"soft_light\",{\"level\":0.5},{\"pair\":[1,\"a\"]},{\"crate\":{\"s\":2.0,\"why\":null}}]")[..]), " text={:?}", text_1.to_string());
    let mut back_2: Result<Vec<Mode>, String> = serde_json::from_str::<Vec<Mode>>(&text_1).map_err(|e| e.to_string());
    assert!((back_2 == (Result::Ok(all_0.to_vec()))), " text={:?}", text_1.to_string());
    let mut missing_3: Result<Mode, String> = serde_json::from_str::<Mode>("{\"crate\": {\"s\": 2}}").map_err(|e| e.to_string());
    assert!((missing_3 == (Result::Ok(all_0[kin_index(4i64)].clone()))), " text={:?}", text_1.to_string());
    let mut run_5: Run = Run { steps: vec![Step::Wait, ({
        let mut t_4: [f32; 2] = [1.0f32, 0.5f32];
        Step::Move { by: t_4, name: Some("n".to_string()), mode: Mode::Level(0.1f32) }
    })] };
    assert!(((serde_json::to_string(&run_5).unwrap())[..] == (*"{\"steps\":[{\"kind\":\"wait\"},{\"kind\":\"move\",\"by\":[1.0,0.5],\"name\":\"n\",\"mode\":{\"level\":0.1}}]}")[..]), " text={:?}", text_1.to_string());
    let mut again_6: Result<Run, String> = serde_json::from_str::<Run>(&(serde_json::to_string(&run_5).unwrap())).map_err(|e| e.to_string());
    assert!((again_6 == (Result::Ok(run_5.clone()))), " text={:?}", text_1.to_string());
    let mut toml_7: Result<Run, String> = toml::from_str::<Run>("[[steps]]\nby = [1, 0.5]\nmode = { level = 0.1 }\nname = \"n\"\nkind = \"move\"\n").map_err(|e| e.to_string());
    assert!((toml_7 == (Result::Ok(Run { steps: vec![run_5.steps[kin_index(1i64)].clone()] }))), " text={:?}", text_1.to_string());
    let mut bad_8: Result<Step, String> = serde_json::from_str::<Step>("{\"by\": [1, 2]}").map_err(|e| e.to_string());
    assert!((bad_8.kin_tag() == 1i64), " left={:?} text={:?}", bad_8.kin_tag(), text_1.to_string());
}

#[test]
fn strings_have_an_order() {
    assert!(((((((*"a")[..] < (*"b")[..]) && ((*"B")[..] < (*"a")[..])) && ((*"ab")[..] > (*"a")[..])) && ((*"a")[..] <= (*"a")[..])) && (!((*"a")[..] >= (*"é")[..]))), "");
    let mut v_0: Vec<(String, i64, f32,)> = vec![("b".to_string(), 2i64, 0.5f32,), ("a".to_string(), 2i64, 1.0f32,), ("a".to_string(), 1i64, 3.0f32,), ("a".to_string(), 1i64, (-1.0f32),)];
    { let k = ({
        let mut acc_1: Vec<(String, i64,)> = Vec::with_capacity(kin_index((KinCast::int(v_0.len())).saturating_sub(0i64).max(0)));
        'w3: for i_2 in 0i64..KinCast::int(v_0.len()) {
            let x_3 = &v_0[kin_index(i_2)];
            { let v = ((*x_3).0.to_string(), (*x_3).1,); acc_1.push(v); };
        }
        acc_1
    }); sort_keys(&mut v_0, k, |a, b| Ord::cmp(&a.0, &b.0).then_with(|| Ord::cmp(&a.1, &b.1))); };
    assert!((v_0 == (vec![("a".to_string(), 1i64, 3.0f32,), ("a".to_string(), 1i64, (-1.0f32),), ("a".to_string(), 2i64, 1.0f32,), ("b".to_string(), 2i64, 0.5f32,)])), "");
    { let k = v_0.to_vec(); sort_keys(&mut v_0, k, |a, b| Ord::cmp(&a.0, &b.0).then_with(|| Ord::cmp(&a.1, &b.1)).then_with(|| a.2.total_cmp(&b.2))); };
    assert!((v_0[kin_index(0i64)].2 == (-1.0f32)), " left={:?}", v_0[kin_index(0i64)].2);
    let mut w_4: Vec<String> = vec!["pear".to_string(), "fig".to_string(), "apple".to_string()];
    { let k = w_4.to_vec(); sort_keys(&mut w_4, k, |a, b| Ord::cmp(&a, &b)); };
    assert!((w_4 == (vec!["apple".to_string(), "fig".to_string(), "pear".to_string()])), "");
}

pub fn Lamp__power() -> &'static f32 { &1.5f32 }

pub fn Lamp__at() -> &'static [f32; 3] {
    static V: OnceLock<[f32; 3]> = OnceLock::new();
    V.get_or_init(|| {
        [0.0f32, 1.0f32, 0.0f32]
    })
}

pub fn Lamp__tags() -> &'static Vec<String> {
    static V: OnceLock<Vec<String>> = OnceLock::new();
    V.get_or_init(|| {
        vec![]
    })
}

pub fn Scene__lamps() -> &'static Vec<Lamp> {
    static V: OnceLock<Vec<Lamp>> = OnceLock::new();
    V.get_or_init(|| {
        vec![]
    })
}

pub fn Scene__best() -> &'static Option<Lamp> {
    static V: OnceLock<Option<Lamp>> = OnceLock::new();
    V.get_or_init(|| {
        None
    })
}

pub fn Scene__seed() -> &'static u32 { &7u32 }

pub fn Scene__gain() -> &'static f64 {
    static V: OnceLock<f64> = OnceLock::new();
    V.get_or_init(|| {
        (0.1f64)
    })
}

pub fn Scene__size() -> &'static (i64, String,) {
    static V: OnceLock<(i64, String,)> = OnceLock::new();
    V.get_or_init(|| {
        (3i64, "m".to_string(),)
    })
}

pub fn Scene__grid() -> &'static [[u8; 2]; 2] { &[[1u8, 2u8], [3u8, 4u8]] }

pub fn Loose__max_depth() -> &'static i64 { &4i64 }

pub fn Kinds__small() -> &'static Vec<u8> {
    static V: OnceLock<Vec<u8>> = OnceLock::new();
    V.get_or_init(|| {
        vec![]
    })
}

pub fn Kinds__wide() -> &'static Option<(i32, u32, u16,)> {
    static V: OnceLock<Option<(i32, u32, u16,)>> = OnceLock::new();
    V.get_or_init(|| {
        None
    })
}

pub fn Kinds__far() -> &'static i64 { &(-1i64) }

pub fn Kinds__real() -> &'static f64 {
    static V: OnceLock<f64> = OnceLock::new();
    V.get_or_init(|| {
        (0.5f64)
    })
}

pub fn Kinds__near() -> &'static f32 { &0.25f32 }

pub fn Kinds__yes() -> &'static bool { &true }

pub fn Kinds__more() -> &'static Vec<(String, Option<f32>,)> {
    static V: OnceLock<Vec<(String, Option<f32>,)>> = OnceLock::new();
    V.get_or_init(|| {
        vec![]
    })
}

pub fn Kinds__nest() -> &'static Vec<Option<Vec<i64>>> {
    static V: OnceLock<Vec<Option<Vec<i64>>>> = OnceLock::new();
    V.get_or_init(|| {
        vec![]
    })
}

pub fn Kinds__m() -> &'static [f32; 3] {
    static V: OnceLock<[f32; 3]> = OnceLock::new();
    V.get_or_init(|| {
        [0.0f32, 0.0f32, 0.0f32]
    })
}

pub fn Kinds__unit() -> &'static Mode {
    static V: OnceLock<Mode> = OnceLock::new();
    V.get_or_init(|| {
        Mode::Off
    })
}

pub fn Kinds__by() -> &'static std::collections::BTreeMap<String, Vec<i64>> {
    static V: OnceLock<std::collections::BTreeMap<String, Vec<i64>>> = OnceLock::new();
    V.get_or_init(|| {
        std::collections::BTreeMap::<String, Vec<i64>>::new()
    })
}

pub fn Kinds__ids() -> &'static std::collections::BTreeMap<i64, Mode> {
    static V: OnceLock<std::collections::BTreeMap<i64, Mode>> = OnceLock::new();
    V.get_or_init(|| {
        std::collections::BTreeMap::<i64, Mode>::new()
    })
}

pub fn Kinds__seen() -> &'static std::collections::BTreeSet<String> {
    static V: OnceLock<std::collections::BTreeSet<String>> = OnceLock::new();
    V.get_or_init(|| {
        std::collections::BTreeSet::<String>::new()
    })
}

trait KinTried<T, E> { fn kin_tag(&self) -> i64; fn Ok__0(&self) -> &T; fn Err__0(&self) -> &E; }
impl<T, E> KinTried<T, E> for Result<T, E> {
    #[inline(always)] fn kin_tag(&self) -> i64 { self.is_err() as i64 }
    #[inline(always)] fn Ok__0(&self) -> &T { match self { Ok(x) => x, _ => unreachable!() } }
    #[inline(always)] fn Err__0(&self) -> &E { match self { Err(x) => x, _ => unreachable!() } }
}

cast!(u8 u16 u32 i32);
trait KinNarrow: Copy { fn u8(self) -> u8; fn u16(self) -> u16; fn u32(self) -> u32; fn i32(self) -> i32; }
macro_rules! narrow { ($($t:ty)*) => { $(impl KinNarrow for $t {
    #[inline(always)] fn u8(self) -> u8 { self as u8 }
    #[inline(always)] fn u16(self) -> u16 { self as u16 }
    #[inline(always)] fn u32(self) -> u32 { self as u32 }
    #[inline(always)] fn i32(self) -> i32 { self as i32 }
})* } }
narrow!(i64 f32 f64 bool u8 u16 u32 i32);
