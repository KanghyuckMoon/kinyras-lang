// Written by Kinyras. Edit the .kin source, not this file.
#![allow(unused_mut, unused_variables, unused_parens, unused_braces, unused_labels, unused_imports, unused_assignments, unreachable_code, dead_code, non_snake_case, clippy::all)]
use super::outside::*;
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

#[derive(Clone, Debug, PartialEq, Copy)]
pub struct World {
    pub outside: i64,
}

#[derive(Clone, Debug, PartialEq, Copy)]
pub struct Lamp {
    pub at: [f32; 3],
    pub strength: f32,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Copy)]
pub struct Light {
    pub sum: [f32; 3],
    pub lamps: i64,
    pub last: Option<Lamp>,
}

fn dot(a_0: [f32; 3], b_1: [f32; 3]) -> f32 {
    (((a_0[0] * b_1[0]) + (a_0[1] * b_1[1])) + (a_0[2] * b_1[2]))
}

fn length(a_0: [f32; 3]) -> f32 {
    (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt()
}

fn cross(a_0: [f32; 3], b_1: [f32; 3]) -> [f32; 3] {
    [((a_0[1] * b_1[2]) - (a_0[2] * b_1[1])), ((a_0[2] * b_1[0]) - (a_0[0] * b_1[2])), ((a_0[0] * b_1[1]) - (a_0[1] * b_1[0]))]
}

fn norm_or(a_0: [f32; 3], other_1: [f32; 3]) -> [f32; 3] {
    let mut l_2: f32 = (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt();
    (if ((l_2 > 1e-9f32) && l_2.is_finite()) {
        vscale(a_0, (1.0f32 / l_2))
    } else {
        other_1
    })
}

fn smoothstep(e0_0: f32, e1_1: f32, x_2: f32) -> f32 {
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

fn tangent_part(v_0: [f32; 3], n_1: [f32; 3]) -> [f32; 3] {
    vsub(v_0, vscale(n_1, (((v_0[0] * n_1[0]) + (v_0[1] * n_1[1])) + (v_0[2] * n_1[2]))))
}

fn to_radians(x_0: f32) -> f32 {
    (x_0 * (3.1415927f32 / 180.0f32))
}

fn to_degrees(x_0: f32) -> f32 {
    (x_0 * 57.29578f32)
}

pub fn fall(d_0: f32) -> f32 {
    #[cfg(all())]
    if let Some(door) = live::door(0) {
        use live::Pack;
        let mut a0 = [0u8; 4]; 
        let mut out = [0u8; 12];
        return unsafe { d_0.put(a0.as_mut_ptr()); door(out.as_mut_ptr(), [a0.as_ptr(), ].as_ptr()); Pack::get(out.as_ptr()) };
    }
    (1.0f32 / (d_0 * d_0))
}

pub fn light(w_0: &World, p_1: [f32; 3], count_2: i64, only_3: &Option<Lamp>) -> Light {
    #[cfg(all())]
    if let Some(door) = live::door(1) {
        use live::Pack;
        let mut a0 = [0u8; 8]; let mut a1 = [0u8; 12]; let mut a2 = [0u8; 8]; let mut a3 = [0u8; 24]; 
        let mut out = [0u8; 52];
        return unsafe { w_0.put(a0.as_mut_ptr()); p_1.put(a1.as_mut_ptr()); count_2.put(a2.as_mut_ptr()); only_3.put(a3.as_mut_ptr()); door(out.as_mut_ptr(), [a0.as_ptr(), a1.as_ptr(), a2.as_ptr(), a3.as_ptr(), ].as_ptr()); Pack::get(out.as_ptr()) };
    }
    let mut out_5: Light = ({
        let mut t_4: [f32; 3] = [0.0f32, 0.0f32, 0.0f32];
        Light { sum: t_4, lamps: 0i64, last: (*only_3).clone() }
    });
    'w1: for k_6 in 0i64..count_2 {
        let mut t_7: Option<Lamp> = lamp(&(*w_0), k_6);
        (if t_7.is_some() {
        } else {
            continue 'w1;
        });
        let l_8 = &(*t_7.as_ref().unwrap());
        let mut t_9: (bool, f32,) = seen(&(*w_0), p_1, (*l_8).at);
        let mut free_10: bool = t_9.0;
        let mut share_11: f32 = t_9.1;
        if ((*l_8).on && free_10) {
            out_5.sum = vadd(out_5.sum, vscale(vsub((*l_8).at, p_1), ((({
                let mut d_13: f32 = ({
                    let mut a_12: [f32; 3] = vsub((*l_8).at, p_1);
                    (((a_12[0] * a_12[0]) + (a_12[1] * a_12[1])) + (a_12[2] * a_12[2])).sqrt()
                });
                (1.0f32 / (d_13 * d_13))
            }) * (*l_8).strength) * share_11)));
            out_5.lamps = (out_5.lamps).wrapping_add(1i64);
            out_5.last = Some((*l_8).clone());
        };
    }
    out_5
}

pub fn tint(c_0: &[u8; 4], by_1: i32) -> ([f32; 4], u16, i32,) {
    #[cfg(all())]
    if let Some(door) = live::door(2) {
        use live::Pack;
        let mut a0 = [0u8; 16]; let mut a1 = [0u8; 4]; 
        let mut out = [0u8; 32];
        return unsafe { c_0.put(a0.as_mut_ptr()); by_1.put(a1.as_mut_ptr()); door(out.as_mut_ptr(), [a0.as_ptr(), a1.as_ptr(), ].as_ptr()); Pack::get(out.as_ptr()) };
    }
    (({
        let mut acc_2: [f32; 4] = [0.0f32; 4];
        'w2: for i_3 in 0i64..4i64 {
            let mut x_4: u8 = (*c_0)[kin_index(i_3)];
            acc_2[kin_index(i_3)] = (KinCast::real(x_4) / 255.0f32);
        }
        acc_2
    }), ((KinNarrow::u16((*c_0)[kin_index(0i64)])).wrapping_mul(256u16)).wrapping_add(KinNarrow::u16((*c_0)[kin_index(1i64)])), (by_1).wrapping_neg(),)
}

/// What `kinyras::live` needs to run changed source in this program
#[cfg(all())]
pub mod live {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// Machine code of a value: the place for the answer, the places of the arguments
    pub type Door = unsafe extern "C" fn(*mut u8, *const *const u8);
    /// Runs an outside value on arguments in the layout of the machine code
    pub type Host = unsafe fn(&[*const u8], *mut u8);
    pub(super) fn door(k: usize) -> Option<Door> {
        let d = DOORS[k].load(Ordering::Acquire);
        // only `kinyras::live` fills the doors, with machine code of this very shape
        (d != 0).then(|| unsafe { std::mem::transmute::<usize, Door>(d) })
    }
    pub(super) trait Pack: Sized {
        const SIZE: usize;
        unsafe fn put(&self, p: *mut u8);
        unsafe fn get(p: *const u8) -> Self;
    }
    macro_rules! plain { ($($t:ty)*) => { $(impl Pack for $t {
        const SIZE: usize = size_of::<$t>();
        unsafe fn put(&self, p: *mut u8) { unsafe { p.cast::<$t>().write_unaligned(*self) } }
        unsafe fn get(p: *const u8) -> $t { unsafe { p.cast::<$t>().read_unaligned() } }
    })* } }
    plain!(i64 f32 f64);
    impl<T: Pack, const N: usize> Pack for [T; N] {
        const SIZE: usize = N * T::SIZE;
        unsafe fn put(&self, p: *mut u8) { for (i, x) in self.iter().enumerate() { unsafe { x.put(p.add(i * T::SIZE)) } } }
        unsafe fn get(p: *const u8) -> [T; N] { std::array::from_fn(|i| unsafe { T::get(p.add(i * T::SIZE)) }) }
    }
    macro_rules! small { ($($t:ty)*) => { $(impl Pack for $t {
        const SIZE: usize = 4;
        unsafe fn put(&self, p: *mut u8) { unsafe { p.cast::<u32>().write_unaligned(*self as u32) } }
        unsafe fn get(p: *const u8) -> $t { unsafe { p.cast::<u32>().read_unaligned() as $t } }
    })* } }
    small!(u8 u16 u32 i32);
    impl Pack for bool {
        const SIZE: usize = 4;
        unsafe fn put(&self, p: *mut u8) { unsafe { p.cast::<i32>().write_unaligned(i32::from(*self)) } }
        unsafe fn get(p: *const u8) -> bool { unsafe { p.cast::<i32>().read_unaligned() != 0 } }
    }
    impl<T: Pack> Pack for Option<T> {
        const SIZE: usize = 4 + T::SIZE;
        unsafe fn put(&self, p: *mut u8) {
            unsafe {
                self.is_some().put(p);
                if let Some(x) = self { x.put(p.add(4)); }
            }
        }
        unsafe fn get(p: *const u8) -> Option<T> { unsafe { bool::get(p).then(|| T::get(p.add(4))) } }
    }
    pub static DOORS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
    /// Values that can be swapped, in the order of `DOORS`, with their types
    pub const ENTRIES: &[(&str, &str)] = &[
        ("fall", "(F32) -> F32"),
        ("light", "({ outside: Int }, V3, Int, { at: V3, strength: F32, on: Bool }?) -> { sum: V3, lamps: Int, last: { at: V3, strength: F32, on: Bool }? }"),
        ("tint", "([Small(U8); 4], Small(I32)) -> ([F32; 4], Small(U16), Small(I32))"),
    ];
    pub const HOSTS: &[(&str, &str, Host)] = &[
        ("lamp", "({ outside: Int }, Int) -> { at: V3, strength: F32, on: Bool }?", |a, out| unsafe { lamp(&Pack::get(a[0]), Pack::get(a[1])).put(out) }),
        ("seen", "({ outside: Int }, V3, V3) -> (Bool, F32)", |a, out| unsafe { seen(&Pack::get(a[0]), Pack::get(a[1]), Pack::get(a[2])).put(out) }),
    ];
    impl Pack for World {
        const SIZE: usize = 8;
        unsafe fn put(&self, p: *mut u8) { unsafe { self.outside.put(p.add(0)); } }
        unsafe fn get(p: *const u8) -> World { unsafe { World { outside: Pack::get(p.add(0)), } } }
    }
    impl Pack for Lamp {
        const SIZE: usize = 20;
        unsafe fn put(&self, p: *mut u8) { unsafe { self.at.put(p.add(0)); self.strength.put(p.add(12)); self.on.put(p.add(16)); } }
        unsafe fn get(p: *const u8) -> Lamp { unsafe { Lamp { at: Pack::get(p.add(0)), strength: Pack::get(p.add(12)), on: Pack::get(p.add(16)), } } }
    }
    impl Pack for Light {
        const SIZE: usize = 44;
        unsafe fn put(&self, p: *mut u8) { unsafe { self.sum.put(p.add(0)); self.lamps.put(p.add(12)); self.last.put(p.add(20)); } }
        unsafe fn get(p: *const u8) -> Light { unsafe { Light { sum: Pack::get(p.add(0)), lamps: Pack::get(p.add(12)), last: Pack::get(p.add(20)), } } }
    }
    impl<T0: Pack, T1: Pack> Pack for (T0, T1,) {
        const SIZE: usize = T0::SIZE + T1::SIZE;
        unsafe fn put(&self, p: *mut u8) { unsafe { self.0.put(p.add(0)); self.1.put(p.add(0 + T0::SIZE)) } }
        unsafe fn get(p: *const u8) -> Self { unsafe { (T0::get(p.add(0)), T1::get(p.add(0 + T0::SIZE)),) } }
    }
    impl<T0: Pack, T1: Pack, T2: Pack> Pack for (T0, T1, T2,) {
        const SIZE: usize = T0::SIZE + T1::SIZE + T2::SIZE;
        unsafe fn put(&self, p: *mut u8) { unsafe { self.0.put(p.add(0)); self.1.put(p.add(0 + T0::SIZE)); self.2.put(p.add(0 + T0::SIZE + T1::SIZE)) } }
        unsafe fn get(p: *const u8) -> Self { unsafe { (T0::get(p.add(0)), T1::get(p.add(0 + T0::SIZE)), T2::get(p.add(0 + T0::SIZE + T1::SIZE)),) } }
    }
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
