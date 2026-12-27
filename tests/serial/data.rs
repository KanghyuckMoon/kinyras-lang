// Written by Kinyras. Edit the .kin source, not this file.
#![allow(unused_mut, unused_variables, unused_parens, unused_braces, unused_labels, unused_imports, unused_assignments, unreachable_code, dead_code, non_snake_case, clippy::all)]
use std::sync::OnceLock;

/// Named so that serde does not take it for a borrowed string
pub type Word = &'static str;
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

/// A string that stays until the program ends, as strings of this file must. The same text is kept only once
pub fn kin_word(s: &str) -> Word {
    static ALL: std::sync::Mutex<std::collections::BTreeSet<Word>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = all.get(s) { return x; }
    let x: Word = s.to_string().leak();
    all.insert(x);
    x
}
/// Reads types with strings inside: serde takes a `&'static str` only out of a text that stays
trait KinRead: Sized { fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error>; }
struct KinAs<T>(T);
impl<'de, T: KinRead> serde::Deserialize<'de> for KinAs<T> { fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> { T::read(d).map(KinAs) } }
impl KinRead for Word { fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> { <String as serde::Deserialize>::deserialize(d).map(|s| kin_word(&s)) } }
impl<T: KinRead> KinRead for Vec<T> { fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> { Ok(<Vec<KinAs<T>> as serde::Deserialize>::deserialize(d)?.into_iter().map(|x| x.0).collect()) } }
impl<T: KinRead> KinRead for Option<T> { fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> { Ok(<Option<KinAs<T>> as serde::Deserialize>::deserialize(d)?.map(|x| x.0)) } }
macro_rules! kin_read { ($([$($g:tt)*] $t:ty,)*) => { $(impl<$($g)*> KinRead for $t { fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> { serde::Deserialize::deserialize(d) } })* } }
kin_read! { [] bool, [] i64, [] u8, [] u16, [] u32, [] i32, [] f32, [] f64, }
impl<T0: KinRead, T1: KinRead> KinRead for (T0, T1,) { fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> { let v = <(KinAs<T0>, KinAs<T1>,) as serde::Deserialize>::deserialize(d)?; Ok((v.0.0, v.1.0,)) } }
impl<T0: KinRead, T1: KinRead, T2: KinRead> KinRead for (T0, T1, T2,) { fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> { let v = <(KinAs<T0>, KinAs<T1>, KinAs<T2>,) as serde::Deserialize>::deserialize(d)?; Ok((v.0.0, v.1.0, v.2.0,)) } }
kin_read! { [T: serde::de::DeserializeOwned] [T; 2], }
kin_read! { [T: serde::de::DeserializeOwned] [T; 3], }

#[derive(Clone, Debug, PartialEq, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Mode {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "soft_light")]
    SoftLight,
    #[serde(rename = "level")]
    Level(f32),
    #[serde(rename = "pair")]
    Pair(i64, #[serde(deserialize_with = "KinRead::read")] Word),
    #[serde(rename = "crate")]
    Box { #[serde(rename = "s")] side: f32, #[serde(default, deserialize_with = "KinRead::read")] why: Option<Word> },
}
impl Mode {
    #[inline(always)] fn kin_tag(&self) -> i64 { match self { Mode::Off { .. } => 0, Mode::SoftLight { .. } => 1, Mode::Level { .. } => 2, Mode::Pair { .. } => 3, Mode::Box { .. } => 4, } }
    #[inline(always)] fn Level__0(&self) -> &f32 { match self { Mode::Level { 0: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Pair__0(&self) -> &i64 { match self { Mode::Pair { 0: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Pair__1(&self) -> &Word { match self { Mode::Pair { 1: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Box__side(&self) -> &f32 { match self { Mode::Box { side: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Box__why(&self) -> &Option<Word> { match self { Mode::Box { why: x, .. } => x, _ => unreachable!() } }
}
kin_read! { [] Mode, }

#[derive(Clone, Debug, PartialEq, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "kind")]
pub enum Step {
    #[serde(rename = "wait")]
    Wait,
    #[serde(rename = "move")]
    Move { by: [f32; 2], #[serde(default, deserialize_with = "KinRead::read")] name: Option<Word>, mode: Mode },
}
impl Step {
    #[inline(always)] fn kin_tag(&self) -> i64 { match self { Step::Wait { .. } => 0, Step::Move { .. } => 1, } }
    #[inline(always)] fn Move__by(&self) -> &[f32; 2] { match self { Step::Move { by: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Move__name(&self) -> &Option<Word> { match self { Step::Move { name: x, .. } => x, _ => unreachable!() } }
    #[inline(always)] fn Move__mode(&self) -> &Mode { match self { Step::Move { mode: x, .. } => x, _ => unreachable!() } }
}
kin_read! { [] Step, }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lamp {
    #[serde(deserialize_with = "KinRead::read")]
    pub name: Word,
    #[serde(default = "Lamp__power__new")]
    pub power: f32,
    #[serde(default = "Lamp__at__new")]
    pub at: [f32; 3],
    #[serde(default = "Lamp__tags__new", skip_serializing_if = "Lamp__tags__same", deserialize_with = "KinRead::read")]
    pub tags: Vec<Word>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "KinRead::read")]
    pub note: Option<Word>,
}
kin_read! { [] Lamp, }
fn Lamp__power__new() -> f32 { Lamp__power().clone() }
fn Lamp__at__new() -> [f32; 3] { Lamp__at().clone() }
fn Lamp__tags__new() -> Vec<Word> { Lamp__tags().clone() }
fn Lamp__tags__same(x: &Vec<Word>) -> bool { x == Lamp__tags() }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    #[serde(rename = "type", deserialize_with = "KinRead::read")]
    pub type_name: Word,
    #[serde(rename = "lamp", default = "Scene__lamps__new")]
    pub lamps: Vec<Lamp>,
    #[serde(default = "Scene__best__new")]
    pub best: Option<Lamp>,
    #[serde(default = "Scene__seed__new")]
    pub seed: u32,
    #[serde(default = "Scene__gain__new")]
    pub gain: f64,
    #[serde(default = "Scene__size__new", deserialize_with = "KinRead::read")]
    pub size: (i64, Word,),
    #[serde(default = "Scene__grid__new")]
    pub grid: [[u8; 2]; 2],
}
kin_read! { [] Scene, }
fn Scene__lamps__new() -> Vec<Lamp> { Scene__lamps().clone() }
fn Scene__best__new() -> Option<Lamp> { Scene__best().clone() }
fn Scene__seed__new() -> u32 { Scene__seed().clone() }
fn Scene__gain__new() -> f64 { Scene__gain().clone() }
fn Scene__size__new() -> (i64, Word,) { Scene__size().clone() }
fn Scene__grid__new() -> [[u8; 2]; 2] { Scene__grid().clone() }

#[derive(Clone, Debug, PartialEq, Copy, serde::Serialize, serde::Deserialize)]
pub struct Loose {
    #[serde(rename = "max-depth", default = "Loose__max_depth__new")]
    pub max_depth: i64,
    #[serde(rename = "on-floor")]
    pub on_floor: bool,
}
kin_read! { [] Loose, }
fn Loose__max_depth__new() -> i64 { Loose__max_depth().clone() }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub steps: Vec<Step>,
}
kin_read! { [] Run, }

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
    #[serde(default = "Kinds__more__new", deserialize_with = "KinRead::read")]
    pub more: Vec<(Word, Option<f32>,)>,
    #[serde(default = "Kinds__nest__new")]
    pub nest: Vec<Option<Vec<i64>>>,
    #[serde(default = "Kinds__m__new", skip_serializing_if = "Kinds__m__same")]
    pub m: [f32; 3],
    #[serde(default = "Kinds__unit__new")]
    pub unit: Mode,
}
kin_read! { [] Kinds, }
fn Kinds__small__new() -> Vec<u8> { Kinds__small().clone() }
fn Kinds__wide__new() -> Option<(i32, u32, u16,)> { Kinds__wide().clone() }
fn Kinds__far__new() -> i64 { Kinds__far().clone() }
fn Kinds__real__new() -> f64 { Kinds__real().clone() }
fn Kinds__near__new() -> f32 { Kinds__near().clone() }
fn Kinds__yes__new() -> bool { Kinds__yes().clone() }
fn Kinds__more__new() -> Vec<(Word, Option<f32>,)> { Kinds__more().clone() }
fn Kinds__nest__new() -> Vec<Option<Vec<i64>>> { Kinds__nest().clone() }
fn Kinds__m__new() -> [f32; 3] { Kinds__m().clone() }
fn Kinds__m__same(x: &[f32; 3]) -> bool { x == Kinds__m() }
fn Kinds__unit__new() -> Mode { Kinds__unit().clone() }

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

pub fn scene(text_0: Word) -> Result<Scene, Word> {
    toml::from_str::<KinAs<Scene>>(text_0).map(|x| x.0).map_err(|e| kin_word(&e.to_string()))
}

pub fn names(text_0: Word) -> Result<Vec<Word>, Word> {
    let mut s_4: Scene = ({
        let mut t_1: Result<Scene, Word> = toml::from_str::<KinAs<Scene>>(text_0).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
        (if (t_1.kin_tag() == 0i64) {
            let got_2 = &(*t_1.Ok__0());
            (*got_2).clone()
        } else {
            let mut why_3: Word = (*t_1.Err__0());
            return Result::Err(why_3);
        })
    });
    if (KinCast::int(s_4.lamps.len()) == 0i64) {
        return ({
            let mut t_5: Word = "no lamps";
            Result::Err(t_5)
        });
    };
    Result::Ok(({
        let mut acc_6: Vec<Word> = Vec::with_capacity(kin_index((KinCast::int(s_4.lamps.len())).saturating_sub(0i64).max(0)));
        'w1: for i_7 in 0i64..KinCast::int(s_4.lamps.len()) {
            let l_8 = &s_4.lamps[kin_index(i_7)];
            { let v = (*l_8).name; acc_6.push(v); };
        }
        acc_6
    }))
}

pub fn power(text_0: Word) -> Result<f32, Word> {
    let mut l_4: Lamp = ({
        let mut t_1: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(text_0).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
        (if (t_1.kin_tag() == 0i64) {
            let got_2 = &(*t_1.Ok__0());
            (*got_2).clone()
        } else {
            let mut why_3: Word = (*t_1.Err__0());
            return Result::Err(why_3);
        })
    });
    let mut t_5: f32 = (l_4.power * 2.0f32);
    Result::Ok(t_5)
}

pub fn why(r_0: &Result<Scene, Word>) -> Word {
    (if ((*r_0).kin_tag() == 0i64) {
        ""
    } else {
        let mut w_1: Word = (*(*r_0).Err__0());
        w_1
    })
}

pub fn lamp(name_0: Word) -> Lamp {
    let mut t_1: Option<Word> = None;
    Lamp { name: name_0, power: 1.5f32, at: [0.0f32, 1.0f32, 0.0f32], tags: vec![], note: t_1 }
}

pub fn told(kind_0: i64, text_1: Word) -> Result<Word, Word> {
    if (kind_0 == 0i64) {
        let mut x_5: Scene = ({
            let mut t_2: Result<Scene, Word> = toml::from_str::<KinAs<Scene>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_2.kin_tag() == 0i64) {
                let got_3 = &(*t_2.Ok__0());
                (*got_3).clone()
            } else {
                let mut why_4: Word = (*t_2.Err__0());
                return Result::Err(why_4);
            })
        });
        return toml::to_string(&x_5).map(|s| kin_word(&s)).map_err(|e| kin_word(&e.to_string()));
    };
    if (kind_0 == 1i64) {
        let mut x_9: Run = ({
            let mut t_6: Result<Run, Word> = toml::from_str::<KinAs<Run>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_6.kin_tag() == 0i64) {
                let got_7 = &(*t_6.Ok__0());
                (*got_7).clone()
            } else {
                let mut why_8: Word = (*t_6.Err__0());
                return Result::Err(why_8);
            })
        });
        return toml::to_string(&x_9).map(|s| kin_word(&s)).map_err(|e| kin_word(&e.to_string()));
    };
    if (kind_0 == 2i64) {
        let mut x_13: Kinds = ({
            let mut t_10: Result<Kinds, Word> = toml::from_str::<KinAs<Kinds>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_10.kin_tag() == 0i64) {
                let got_11 = &(*t_10.Ok__0());
                (*got_11).clone()
            } else {
                let mut why_12: Word = (*t_10.Err__0());
                return Result::Err(why_12);
            })
        });
        return toml::to_string(&x_13).map(|s| kin_word(&s)).map_err(|e| kin_word(&e.to_string()));
    };
    if (kind_0 == 3i64) {
        let mut x_17: Scene = ({
            let mut t_14: Result<Scene, Word> = serde_json::from_str::<KinAs<Scene>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_14.kin_tag() == 0i64) {
                let got_15 = &(*t_14.Ok__0());
                (*got_15).clone()
            } else {
                let mut why_16: Word = (*t_14.Err__0());
                return Result::Err(why_16);
            })
        });
        return ({
            let mut t_18: Word = kin_word(&serde_json::to_string_pretty(&x_17).unwrap());
            Result::Ok(t_18)
        });
    };
    if (kind_0 == 4i64) {
        let mut x_22: Run = ({
            let mut t_19: Result<Run, Word> = serde_json::from_str::<KinAs<Run>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_19.kin_tag() == 0i64) {
                let got_20 = &(*t_19.Ok__0());
                (*got_20).clone()
            } else {
                let mut why_21: Word = (*t_19.Err__0());
                return Result::Err(why_21);
            })
        });
        return ({
            let mut t_23: Word = kin_word(&serde_json::to_string(&x_22).unwrap());
            Result::Ok(t_23)
        });
    };
    if (kind_0 == 5i64) {
        let mut x_27: Kinds = ({
            let mut t_24: Result<Kinds, Word> = serde_json::from_str::<KinAs<Kinds>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_24.kin_tag() == 0i64) {
                let got_25 = &(*t_24.Ok__0());
                (*got_25).clone()
            } else {
                let mut why_26: Word = (*t_24.Err__0());
                return Result::Err(why_26);
            })
        });
        return ({
            let mut t_28: Word = kin_word(&serde_json::to_string(&x_27).unwrap());
            Result::Ok(t_28)
        });
    };
    if (kind_0 == 6i64) {
        let mut x_32: Vec<Mode> = ({
            let mut t_29: Result<Vec<Mode>, Word> = serde_json::from_str::<KinAs<Vec<Mode>>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_29.kin_tag() == 0i64) {
                let got_30 = &(*t_29.Ok__0());
                (*got_30).to_vec()
            } else {
                let mut why_31: Word = (*t_29.Err__0());
                return Result::Err(why_31);
            })
        });
        return ({
            let mut t_33: Word = kin_word(&serde_json::to_string_pretty(&x_32).unwrap());
            Result::Ok(t_33)
        });
    };
    let mut x_37: Loose = ({
        let mut t_34: Result<Loose, Word> = serde_json::from_str::<KinAs<Loose>>(text_1).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
        (if (t_34.kin_tag() == 0i64) {
            let got_35 = &(*t_34.Ok__0());
            (*got_35).clone()
        } else {
            let mut why_36: Word = (*t_34.Err__0());
            return Result::Err(why_36);
        })
    });
    let mut t_38: Word = kin_word(&serde_json::to_string(&x_37).unwrap());
    Result::Ok(t_38)
}

pub fn told_all(kind_0: i64, texts_1: &[Word]) -> Vec<Word> {
    let mut acc_2: Vec<Word> = Vec::with_capacity(kin_index((KinCast::int((*texts_1).len())).saturating_sub(0i64).max(0)));
    'w2: for i_3 in 0i64..KinCast::int((*texts_1).len()) {
        let mut t_4: Word = (*texts_1)[kin_index(i_3)];
        { let v = ({
            let mut t_5: Result<Word, Word> = told(kind_0, t_4);
            (if (t_5.kin_tag() == 0i64) {
                let mut x_6: Word = (*t_5.Ok__0());
                x_6
            } else {
                let mut why_7: Word = (*t_5.Err__0());
                why_7
            })
        }); acc_2.push(v); };
    }
    acc_2
}

#[test]
fn toml_goes_there_and_back() {
    let mut text_0: Word = "type = \"room\"\nseed = 9\n\n[[lamp]]\nname = \"b\"\npower = 0.1\n\n[[lamp]]\nname = \"a\"\ntags = [\"x\", \"y\"]\n";
    let mut t_1: Result<Scene, Word> = toml::from_str::<KinAs<Scene>>(text_0).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    (if (t_1.kin_tag() == 0i64) {
    } else {
        assert!(false, " text={:?}", text_0);
        return;
    });
    let s_2 = &(*t_1.Ok__0());
    assert!(((((((*s_2).seed == 9u32) && (KinCast::int((*s_2).lamps.len()) == 2i64)) && ((*s_2).lamps[kin_index(0i64)].power == 0.1f32)) && ((*s_2).lamps[kin_index(1i64)].power == 1.5f32)) && ((*s_2).lamps[kin_index(1i64)].tags == (vec!["x", "y"]))), " left={:?} left={:?} left={:?} left={:?} text={:?}", (*s_2).seed, KinCast::int((*s_2).lamps.len()), (*s_2).lamps[kin_index(0i64)].power, (*s_2).lamps[kin_index(1i64)].power, text_0);
    assert!((((((!(*s_2).lamps[kin_index(1i64)].note.is_some()) && (!(*s_2).best.is_some())) && ((*s_2).gain == (0.1f64))) && ((*s_2).size.1 == "m")) && ((*s_2).grid[kin_index(1i64)][kin_index(0i64)] == 3u8)), " left={:?} right={:?} left={:?} left={:?} text={:?}", (*s_2).gain, (0.1f64), (*s_2).size.1, (*s_2).grid[kin_index(1i64)][kin_index(0i64)], text_0);
    let mut t_3: Result<Word, Word> = toml::to_string(&(*s_2)).map(|s| kin_word(&s)).map_err(|e| kin_word(&e.to_string()));
    (if (t_3.kin_tag() == 0i64) {
    } else {
        assert!(false, " text={:?}", text_0);
        return;
    });
    let mut out_4: Word = (*t_3.Ok__0());
    assert!((out_4 == "type = \"room\"\nseed = 9\ngain = 0.1\nsize = [3, \"m\"]\ngrid = [[1, 2], [3, 4]]\n\n[[lamp]]\nname = \"b\"\npower = 0.10000000149011612\nat = [0.0, 1.0, 0.0]\n\n[[lamp]]\nname = \"a\"\npower = 1.5\nat = [0.0, 1.0, 0.0]\ntags = [\"x\", \"y\"]\n"), " out={:?} text={:?}", out_4, text_0);
    assert!(((toml::from_str::<KinAs<Scene>>(out_4).map(|x| x.0).map_err(|e| kin_word(&e.to_string()))) == (Result::Ok((*s_2).clone()))), " out={:?} text={:?}", out_4, text_0);
    assert!(((names(text_0)) == (Result::Ok(vec!["b", "a"]))), " out={:?} text={:?}", out_4, text_0);
    assert!(((names("type = \"room\"")) == (({
        let mut t_5: Word = "no lamps";
        Result::Err(t_5)
    }))), " out={:?} text={:?}", out_4, text_0);
}

#[test]
fn json_is_short_and_exact() {
    let mut l_3: Lamp = ({
        let mut t_2: Lamp = ({
            let mut name_0: Word = "é";
            let mut t_1: Option<Word> = None;
            Lamp { name: name_0, power: 1.5f32, at: [0.0f32, 1.0f32, 0.0f32], tags: vec![], note: t_1 }
        });
        Lamp { name: t_2.name, power: 0.1f32, at: t_2.at, tags: vec!["q\"\n"], note: t_2.note }
    });
    let mut left_4: Word = kin_word(&serde_json::to_string(&l_3).unwrap());
    assert!((left_4 == "{\"name\":\"é\",\"power\":0.1,\"at\":[0.0,1.0,0.0],\"tags\":[\"q\\\"\\n\"]}"), " left={:?}", left_4);
    let mut left_7: Word = kin_word(&serde_json::to_string(&(({
        let mut name_5: Word = "a";
        let mut t_6: Option<Word> = None;
        Lamp { name: name_5, power: 1.5f32, at: [0.0f32, 1.0f32, 0.0f32], tags: vec![], note: t_6 }
    }))).unwrap());
    assert!((left_7 == "{\"name\":\"a\",\"power\":1.5,\"at\":[0.0,1.0,0.0]}"), " left={:?}", left_7);
    assert!(((kin_word(&serde_json::to_string(&(vec![1i64, 2i64])).unwrap()) == "[1,2]") && (kin_word(&serde_json::to_string(&((1i64, "a", 2.5f32,))).unwrap()) == "[1,\"a\",2.5]")), "");
    let mut left_9: Word = kin_word(&serde_json::to_string_pretty(&(({
        let mut t_8: bool = true;
        Loose { max_depth: 4i64, on_floor: t_8 }
    }))).unwrap());
    assert!((left_9 == "{\n  \"max-depth\": 4,\n  \"on-floor\": true\n}"), " left={:?}", left_9);
    let mut back_10: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(kin_word(&serde_json::to_string(&l_3).unwrap())).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((back_10 == (Result::Ok(l_3.clone()))), "");
    assert!(((('b2: {
        let mut text_11: Word = "{\"name\": \"a\", \"power\": 2}";
        let mut l_15: Lamp = ({
            let mut t_12: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(text_11).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_12.kin_tag() == 0i64) {
                let got_13 = &(*t_12.Ok__0());
                (*got_13).clone()
            } else {
                let mut why_14: Word = (*t_12.Err__0());
                break 'b2 Result::Err(why_14);
            })
        });
        let mut t_16: f32 = (l_15.power * 2.0f32);
        Result::Ok(t_16)
    })) == (Result::Ok(4.0f32))), "");
    let mut v_17: Result<Vec<(Word, Option<f32>,)>, Word> = serde_json::from_str::<KinAs<Vec<(Word, Option<f32>,)>>>("[[\"a\", null], [\"b\", 2]]").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((v_17 == (Result::Ok(vec![("a", None,), ("b", Some(2.0f32),)]))), "");
}

#[test]
fn what_is_wrong_is_said() {
    let mut left_3: Word = ({
        let mut r_1: Result<Scene, Word> = ({
            let mut text_0: Word = "type = 3";
            toml::from_str::<KinAs<Scene>>(text_0).map(|x| x.0).map_err(|e| kin_word(&e.to_string()))
        });
        (if (r_1.kin_tag() == 0i64) {
            ""
        } else {
            let mut w_2: Word = (*r_1.Err__0());
            w_2
        })
    });
    assert!((left_3 == "TOML parse error at line 1, column 8\n  |\n1 | type = 3\n  |        ^\ninvalid type: integer `3`, expected a string\n"), " left={:?}", left_3);
    let mut left_7: Word = ({
        let mut r_5: Result<Scene, Word> = ({
            let mut text_4: Word = "type = \"a\"\nsead = 3";
            toml::from_str::<KinAs<Scene>>(text_4).map(|x| x.0).map_err(|e| kin_word(&e.to_string()))
        });
        (if (r_5.kin_tag() == 0i64) {
            ""
        } else {
            let mut w_6: Word = (*r_5.Err__0());
            w_6
        })
    });
    assert!((left_7 == "TOML parse error at line 2, column 1\n  |\n2 | sead = 3\n  | ^^^^\nunknown field `sead`, expected one of `type`, `lamp`, `best`, `seed`, `gain`, `size`, `grid`\n"), " left={:?}", left_7);
    assert!(((('b4: {
        let mut text_8: Word = "{\"power\": 2}";
        let mut l_12: Lamp = ({
            let mut t_9: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(text_8).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_9.kin_tag() == 0i64) {
                let got_10 = &(*t_9.Ok__0());
                (*got_10).clone()
            } else {
                let mut why_11: Word = (*t_9.Err__0());
                break 'b4 Result::Err(why_11);
            })
        });
        let mut t_13: f32 = (l_12.power * 2.0f32);
        Result::Ok(t_13)
    })) == (({
        let mut t_14: Word = "missing field `name` at line 1 column 12";
        Result::Err(t_14)
    }))), "");
    assert!(((('b5: {
        let mut text_15: Word = "{\"name\": \"a\", \"name\": \"b\"}";
        let mut l_19: Lamp = ({
            let mut t_16: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(text_15).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_16.kin_tag() == 0i64) {
                let got_17 = &(*t_16.Ok__0());
                (*got_17).clone()
            } else {
                let mut why_18: Word = (*t_16.Err__0());
                break 'b5 Result::Err(why_18);
            })
        });
        let mut t_20: f32 = (l_19.power * 2.0f32);
        Result::Ok(t_20)
    })) == (({
        let mut t_21: Word = "duplicate field `name` at line 1 column 20";
        Result::Err(t_21)
    }))), "");
    assert!(((('b6: {
        let mut text_22: Word = "{\"name\": \"a\"} x";
        let mut l_26: Lamp = ({
            let mut t_23: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(text_22).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_23.kin_tag() == 0i64) {
                let got_24 = &(*t_23.Ok__0());
                (*got_24).clone()
            } else {
                let mut why_25: Word = (*t_23.Err__0());
                break 'b6 Result::Err(why_25);
            })
        });
        let mut t_27: f32 = (l_26.power * 2.0f32);
        Result::Ok(t_27)
    })) == (({
        let mut t_28: Word = "trailing characters at line 1 column 15";
        Result::Err(t_28)
    }))), "");
    assert!(((('b7: {
        let mut text_29: Word = "[]";
        let mut l_33: Lamp = ({
            let mut t_30: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(text_29).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_30.kin_tag() == 0i64) {
                let got_31 = &(*t_30.Ok__0());
                (*got_31).clone()
            } else {
                let mut why_32: Word = (*t_30.Err__0());
                break 'b7 Result::Err(why_32);
            })
        });
        let mut t_34: f32 = (l_33.power * 2.0f32);
        Result::Ok(t_34)
    })) == (({
        let mut t_35: Word = "invalid length 0, expected struct Lamp with 5 elements at line 1 column 2";
        Result::Err(t_35)
    }))), "");
    assert!(((('b8: {
        let mut text_36: Word = "[\"a\"]";
        let mut l_40: Lamp = ({
            let mut t_37: Result<Lamp, Word> = serde_json::from_str::<KinAs<Lamp>>(text_36).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
            (if (t_37.kin_tag() == 0i64) {
                let got_38 = &(*t_37.Ok__0());
                (*got_38).clone()
            } else {
                let mut why_39: Word = (*t_37.Err__0());
                break 'b8 Result::Err(why_39);
            })
        });
        let mut t_41: f32 = (l_40.power * 2.0f32);
        Result::Ok(t_41)
    })) == (Result::Ok(3.0f32))), "");
    let mut m_42: Result<Mode, Word> = serde_json::from_str::<KinAs<Mode>>("\"on\"").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((m_42 == (({
        let mut t_43: Word = "unknown variant `on`, expected one of `off`, `soft_light`, `level`, `pair`, `crate` at line 1 column 4";
        Result::Err(t_43)
    }))), "");
    let mut n_44: Result<Mode, Word> = serde_json::from_str::<KinAs<Mode>>("{\"pair\": [1]}").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((n_44 == (({
        let mut t_45: Word = "invalid length 1, expected tuple variant Mode::Pair with 2 elements at line 1 column 12";
        Result::Err(t_45)
    }))), "");
    let mut u_46: Result<Vec<u8>, Word> = serde_json::from_str::<KinAs<Vec<u8>>>("[1, 256]").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((u_46 == (({
        let mut t_47: Word = "invalid value: integer `256`, expected u8 at line 1 column 7";
        Result::Err(t_47)
    }))), "");
    let mut o_48: Result<Loose, Word> = serde_json::from_str::<KinAs<Loose>>("{\"on-floor\": true, \"other\": [1, {}]}").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((o_48 == (Result::Ok(({
        let mut t_49: bool = true;
        Loose { max_depth: 4i64, on_floor: t_49 }
    })))), "");
}

#[test]
fn choices_in_files() {
    let mut all_2: Vec<Mode> = vec![Mode::Off, Mode::SoftLight, Mode::Level(0.5f32), ({
        let mut t_0: Word = "a";
        Mode::Pair(1i64, t_0)
    }), ({
        let mut t_1: Option<Word> = None;
        Mode::Box { side: 2.0f32, why: t_1 }
    })];
    let mut text_3: Word = kin_word(&serde_json::to_string(&all_2).unwrap());
    assert!((text_3 == "[\"off\",\"soft_light\",{\"level\":0.5},{\"pair\":[1,\"a\"]},{\"crate\":{\"s\":2.0,\"why\":null}}]"), " text={:?}", text_3);
    let mut back_4: Result<Vec<Mode>, Word> = serde_json::from_str::<KinAs<Vec<Mode>>>(text_3).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((back_4 == (Result::Ok(all_2.to_vec()))), " text={:?}", text_3);
    let mut missing_5: Result<Mode, Word> = serde_json::from_str::<KinAs<Mode>>("{\"crate\": {\"s\": 2}}").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((missing_5 == (Result::Ok(all_2[kin_index(4i64)].clone()))), " text={:?}", text_3);
    let mut run_8: Run = Run { steps: vec![Step::Wait, ({
        let mut t_6: [f32; 2] = [1.0f32, 0.5f32];
        let mut t_7: Option<Word> = Some("n");
        Step::Move { by: t_6, name: t_7, mode: Mode::Level(0.1f32) }
    })] };
    let mut left_9: Word = kin_word(&serde_json::to_string(&run_8).unwrap());
    assert!((left_9 == "{\"steps\":[{\"kind\":\"wait\"},{\"kind\":\"move\",\"by\":[1.0,0.5],\"name\":\"n\",\"mode\":{\"level\":0.1}}]}"), " left={:?} text={:?}", left_9, text_3);
    let mut again_10: Result<Run, Word> = serde_json::from_str::<KinAs<Run>>(kin_word(&serde_json::to_string(&run_8).unwrap())).map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((again_10 == (Result::Ok(run_8.clone()))), " text={:?}", text_3);
    let mut toml_11: Result<Run, Word> = toml::from_str::<KinAs<Run>>("[[steps]]\nby = [1, 0.5]\nmode = { level = 0.1 }\nname = \"n\"\nkind = \"move\"\n").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((toml_11 == (Result::Ok(Run { steps: vec![run_8.steps[kin_index(1i64)].clone()] }))), " text={:?}", text_3);
    let mut bad_12: Result<Step, Word> = serde_json::from_str::<KinAs<Step>>("{\"by\": [1, 2]}").map(|x| x.0).map_err(|e| kin_word(&e.to_string()));
    assert!((bad_12.kin_tag() == 1i64), " left={:?} text={:?}", bad_12.kin_tag(), text_3);
}

#[test]
fn strings_have_an_order() {
    assert!(((((("a" < "b") && ("B" < "a")) && ("ab" > "a")) && ("a" <= "a")) && (!("a" >= "é"))), "");
    let mut v_0: Vec<(Word, i64, f32,)> = vec![("b", 2i64, 0.5f32,), ("a", 2i64, 1.0f32,), ("a", 1i64, 3.0f32,), ("a", 1i64, (-1.0f32),)];
    { let k = ({
        let mut acc_1: Vec<(Word, i64,)> = Vec::with_capacity(kin_index((KinCast::int(v_0.len())).saturating_sub(0i64).max(0)));
        'w3: for i_2 in 0i64..KinCast::int(v_0.len()) {
            let mut x_3: (Word, i64, f32,) = v_0[kin_index(i_2)];
            { let v = (x_3.0, x_3.1,); acc_1.push(v); };
        }
        acc_1
    }); sort_keys(&mut v_0, k, |a, b| Ord::cmp(&a.0, &b.0).then_with(|| Ord::cmp(&a.1, &b.1))); };
    assert!((v_0 == (vec![("a", 1i64, 3.0f32,), ("a", 1i64, (-1.0f32),), ("a", 2i64, 1.0f32,), ("b", 2i64, 0.5f32,)])), "");
    { let k = v_0.to_vec(); sort_keys(&mut v_0, k, |a, b| Ord::cmp(&a.0, &b.0).then_with(|| Ord::cmp(&a.1, &b.1)).then_with(|| a.2.total_cmp(&b.2))); };
    assert!((v_0[kin_index(0i64)].2 == (-1.0f32)), " left={:?}", v_0[kin_index(0i64)].2);
    let mut w_4: Vec<Word> = vec!["pear", "fig", "apple"];
    { let k = w_4.to_vec(); sort_keys(&mut w_4, k, |a, b| Ord::cmp(&a, &b)); };
    assert!((w_4 == (vec!["apple", "fig", "pear"])), "");
}

pub fn Lamp__power() -> &'static f32 { &1.5f32 }

pub fn Lamp__at() -> &'static [f32; 3] {
    static V: OnceLock<[f32; 3]> = OnceLock::new();
    V.get_or_init(|| {
        [0.0f32, 1.0f32, 0.0f32]
    })
}

pub fn Lamp__tags() -> &'static Vec<Word> {
    static V: OnceLock<Vec<Word>> = OnceLock::new();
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

pub fn Scene__size() -> &'static (i64, Word,) {
    static V: OnceLock<(i64, Word,)> = OnceLock::new();
    V.get_or_init(|| {
        (3i64, "m",)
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

pub fn Kinds__more() -> &'static Vec<(Word, Option<f32>,)> {
    static V: OnceLock<Vec<(Word, Option<f32>,)>> = OnceLock::new();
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

trait KinTried<T> { fn kin_tag(&self) -> i64; fn Ok__0(&self) -> &T; fn Err__0(&self) -> &Word; }
impl<T> KinTried<T> for Result<T, Word> {
    #[inline(always)] fn kin_tag(&self) -> i64 { self.is_err() as i64 }
    #[inline(always)] fn Ok__0(&self) -> &T { match self { Ok(x) => x, _ => unreachable!() } }
    #[inline(always)] fn Err__0(&self) -> &Word { match self { Err(x) => x, _ => unreachable!() } }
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
