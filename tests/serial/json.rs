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
pub struct Tool {
    pub name: String,
    #[serde(default = "Tool__more__new")]
    pub more: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<serde_json::Value>,
}
fn Tool__more__new() -> serde_json::Value { Tool__more().clone() }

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

pub fn json_null() -> &'static serde_json::Value {
    static V: OnceLock<serde_json::Value> = OnceLock::new();
    V.get_or_init(|| {
        serde_json::Value::Null
    })
}

pub fn doc(n_0: i64, name_1: &str) -> serde_json::Value {
    serde_json::Value::Object(vec![("a".to_string(), serde_json::Value::from(n_0),), ("b".to_string(), serde_json::Value::Array(vec![serde_json::Value::from((1.5f64)), serde_json::Value::String((*name_1).to_string()), serde_json::Value::Null, serde_json::Value::Bool(true)]),), ("c".to_string(), serde_json::Value::Object(vec![("d".to_string(), serde_json::Value::Array(vec![serde_json::Value::from(n_0), serde_json::Value::from((n_0).wrapping_add(1i64))]),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>())
}

pub fn title<'a>(j_0: &'a serde_json::Value) -> &'a str {
    let mut t_9: Option<&str> = ({
        let mut j_7: &serde_json::Value = ({
            let mut key_4: String = "title".to_string();
            let mut t_6: Option<&serde_json::Value> = (if ((*j_0).kin_tag() == 7i64) {
                let m_5 = &(*(*j_0).Map__0());
                (*m_5).get(&key_4)
            } else {
                None
            });
            (if t_6.is_some() {
                (*t_6.as_ref().unwrap())
            } else {
                &(*json_null())
            })
        });
        (if ((*j_7).kin_tag() == 5i64) {
            let mut s_8: &str = &(*(*j_7).Str__0())[..];
            Some(s_8)
        } else {
            None
        })
    });
    (if t_9.is_some() {
        (*t_9.as_ref().unwrap())
    } else {
        "no title"
    })
}

pub fn second(j_0: &serde_json::Value) -> Result<String, String> {
    let mut s_11: &str = ({
        let mut t_9: Option<&str> = ({
            let mut j_7: &serde_json::Value = ({
                let mut key_4: String = "who".to_string();
                let mut t_6: Option<&serde_json::Value> = (if ((*j_0).kin_tag() == 7i64) {
                    let m_5 = &(*(*j_0).Map__0());
                    (*m_5).get(&key_4)
                } else {
                    None
                });
                (if t_6.is_some() {
                    (*t_6.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            (if ((*j_7).kin_tag() == 5i64) {
                let mut s_8: &str = &(*(*j_7).Str__0())[..];
                Some(s_8)
            } else {
                None
            })
        });
        (if t_9.is_some() {
            let mut got_10: &str = (*t_9.as_ref().unwrap());
            got_10
        } else {
            return Result::Err("no who".to_string());
        })
    });
    Result::Ok(format!("{} {}", s_11, ({
        let mut t_28: Option<i64> = ({
            let mut j_26: &serde_json::Value = ({
                let mut j_21: &serde_json::Value = ({
                    let mut key_18: String = "n".to_string();
                    let mut t_20: Option<&serde_json::Value> = (if ((*j_0).kin_tag() == 7i64) {
                        let m_19 = &(*(*j_0).Map__0());
                        (*m_19).get(&key_18)
                    } else {
                        None
                    });
                    (if t_20.is_some() {
                        (*t_20.as_ref().unwrap())
                    } else {
                        &(*json_null())
                    })
                });
                let mut at_22: i64 = 1i64;
                let mut t_25: Option<&serde_json::Value> = ({
                    let mut j_23: &serde_json::Value = j_21;
                    (if ((*j_23).kin_tag() == 6i64) {
                        let mut v_24: &[serde_json::Value] = &(*(*j_23).List__0())[..];
                        (if ((at_22 >= 0i64) && (at_22 < KinCast::int((*v_24).len()))) {
                            Some(&(*v_24)[kin_index(at_22)])
                        } else {
                            None
                        })
                    } else {
                        None
                    })
                });
                (if t_25.is_some() {
                    (*t_25.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            (if ((*j_26).kin_tag() == 2i64) {
                let mut x_27: i64 = (*j_26).Int__0();
                Some(x_27)
            } else {
                None
            })
        });
        (if t_28.is_some() {
            (*t_28.as_ref().unwrap())
        } else {
            (-1i64)
        })
    })))
}

pub fn kind(j_0: &serde_json::Value) -> String {
    (if ((*j_0).kin_tag() == 0i64) {
        "null".to_string()
    } else {
        (if ((*j_0).kin_tag() == 1i64) {
            "bool".to_string()
        } else {
            (if ((*j_0).kin_tag() == 5i64) {
                "str".to_string()
            } else {
                (if ((*j_0).kin_tag() == 6i64) {
                    "list".to_string()
                } else {
                    (if ((*j_0).kin_tag() == 7i64) {
                        "map".to_string()
                    } else {
                        "number".to_string()
                    })
                })
            })
        })
    })
}

pub fn about(j_0: &serde_json::Value) -> String {
    let mut out_53: Vec<String> = vec![format!("{:?} {:?} {:?} {:?} {:?} {} {} {} {} {}", &((if ((*j_0).kin_tag() == 5i64) {
        let s_1 = &(*(*j_0).Str__0());
        Some(&(*s_1)[..])
    } else {
        None
    })), (if ((*j_0).kin_tag() == 1i64) {
        let mut x_2: bool = (*j_0).Bool__0();
        Some(x_2)
    } else {
        None
    }), (if ((*j_0).kin_tag() == 2i64) {
        let mut x_3: i64 = (*j_0).Int__0();
        Some(x_3)
    } else {
        None
    }), (if (((*j_0).kin_tag() == 2i64) && ({
        let mut x_4: i64 = (*j_0).Int__0();
        (x_4 >= 0i64)
    })) {
        let mut x_5: i64 = (*j_0).Int__0();
        Some(x_5)
    } else {
        None
    }), (if ((*j_0).kin_tag() == 4i64) {
        let mut x_6: f64 = (*j_0).Num__0();
        Some(x_6)
    } else {
        (if ((*j_0).kin_tag() == 2i64) {
            let mut x_7: i64 = (*j_0).Int__0();
            Some(KinCast::wide(x_7))
        } else {
            (if ((*j_0).kin_tag() == 3i64) {
                let mut x_8: i64 = (*j_0).U64__0();
                Some((KinCast::wide(((((x_8) as u64).wrapping_shr((1i64) as u32) as i64) | (x_8 & 1i64))) * (2.0f64)))
            } else {
                None
            })
        })
    }), ((*j_0).kin_tag() == 0i64), ((*j_0).kin_tag() == 5i64), ((((*j_0).kin_tag() == 2i64) || ((*j_0).kin_tag() == 3i64)) || ((*j_0).kin_tag() == 4i64)), ((*j_0).kin_tag() == 6i64), ((*j_0).kin_tag() == 7i64)), ({
        let mut j_12: &serde_json::Value = ({
            let mut key_9: String = "more".to_string();
            let mut t_11: Option<&serde_json::Value> = (if ((*j_0).kin_tag() == 7i64) {
                let m_10 = &(*(*j_0).Map__0());
                (*m_10).get(&key_9)
            } else {
                None
            });
            (if t_11.is_some() {
                (*t_11.as_ref().unwrap())
            } else {
                &(*json_null())
            })
        });
        format!("{:?} {:?} {:?} {:?} {:?} {} {} {} {} {}", &(({
            let mut j_13: &serde_json::Value = j_12;
            (if ((*j_13).kin_tag() == 5i64) {
                let mut s_14: &str = &(*(*j_13).Str__0())[..];
                Some(s_14)
            } else {
                None
            })
        })), ({
            let mut j_15: &serde_json::Value = j_12;
            (if ((*j_15).kin_tag() == 1i64) {
                let mut x_16: bool = (*j_15).Bool__0();
                Some(x_16)
            } else {
                None
            })
        }), ({
            let mut j_17: &serde_json::Value = j_12;
            (if ((*j_17).kin_tag() == 2i64) {
                let mut x_18: i64 = (*j_17).Int__0();
                Some(x_18)
            } else {
                None
            })
        }), ({
            let mut j_19: &serde_json::Value = j_12;
            (if (((*j_19).kin_tag() == 2i64) && ({
                let mut x_20: i64 = (*j_19).Int__0();
                (x_20 >= 0i64)
            })) {
                let mut x_21: i64 = (*j_19).Int__0();
                Some(x_21)
            } else {
                None
            })
        }), ({
            let mut j_22: &serde_json::Value = j_12;
            (if ((*j_22).kin_tag() == 4i64) {
                let mut x_23: f64 = (*j_22).Num__0();
                Some(x_23)
            } else {
                (if ((*j_22).kin_tag() == 2i64) {
                    let mut x_24: i64 = (*j_22).Int__0();
                    Some(KinCast::wide(x_24))
                } else {
                    (if ((*j_22).kin_tag() == 3i64) {
                        let mut x_25: i64 = (*j_22).U64__0();
                        Some((KinCast::wide(((((x_25) as u64).wrapping_shr((1i64) as u32) as i64) | (x_25 & 1i64))) * (2.0f64)))
                    } else {
                        None
                    })
                })
            })
        }), ({
            let mut j_26: &serde_json::Value = j_12;
            ((*j_26).kin_tag() == 0i64)
        }), ({
            let mut j_27: &serde_json::Value = j_12;
            ((*j_27).kin_tag() == 5i64)
        }), ({
            let mut j_28: &serde_json::Value = j_12;
            ((((*j_28).kin_tag() == 2i64) || ((*j_28).kin_tag() == 3i64)) || ((*j_28).kin_tag() == 4i64))
        }), ({
            let mut j_29: &serde_json::Value = j_12;
            ((*j_29).kin_tag() == 6i64)
        }), ({
            let mut j_30: &serde_json::Value = j_12;
            ((*j_30).kin_tag() == 7i64)
        }))
    }), ({
        let mut j_34: &serde_json::Value = ({
            let mut at_31: i64 = 0i64;
            let mut t_33: Option<&serde_json::Value> = (if ((*j_0).kin_tag() == 6i64) {
                let v_32 = &(*(*j_0).List__0());
                (if ((at_31 >= 0i64) && (at_31 < KinCast::int((*v_32).len()))) {
                    Some(&(*v_32)[kin_index(at_31)])
                } else {
                    None
                })
            } else {
                None
            });
            (if t_33.is_some() {
                (*t_33.as_ref().unwrap())
            } else {
                &(*json_null())
            })
        });
        format!("{:?} {:?} {:?} {:?} {:?} {} {} {} {} {}", &(({
            let mut j_35: &serde_json::Value = j_34;
            (if ((*j_35).kin_tag() == 5i64) {
                let mut s_36: &str = &(*(*j_35).Str__0())[..];
                Some(s_36)
            } else {
                None
            })
        })), ({
            let mut j_37: &serde_json::Value = j_34;
            (if ((*j_37).kin_tag() == 1i64) {
                let mut x_38: bool = (*j_37).Bool__0();
                Some(x_38)
            } else {
                None
            })
        }), ({
            let mut j_39: &serde_json::Value = j_34;
            (if ((*j_39).kin_tag() == 2i64) {
                let mut x_40: i64 = (*j_39).Int__0();
                Some(x_40)
            } else {
                None
            })
        }), ({
            let mut j_41: &serde_json::Value = j_34;
            (if (((*j_41).kin_tag() == 2i64) && ({
                let mut x_42: i64 = (*j_41).Int__0();
                (x_42 >= 0i64)
            })) {
                let mut x_43: i64 = (*j_41).Int__0();
                Some(x_43)
            } else {
                None
            })
        }), ({
            let mut j_44: &serde_json::Value = j_34;
            (if ((*j_44).kin_tag() == 4i64) {
                let mut x_45: f64 = (*j_44).Num__0();
                Some(x_45)
            } else {
                (if ((*j_44).kin_tag() == 2i64) {
                    let mut x_46: i64 = (*j_44).Int__0();
                    Some(KinCast::wide(x_46))
                } else {
                    (if ((*j_44).kin_tag() == 3i64) {
                        let mut x_47: i64 = (*j_44).U64__0();
                        Some((KinCast::wide(((((x_47) as u64).wrapping_shr((1i64) as u32) as i64) | (x_47 & 1i64))) * (2.0f64)))
                    } else {
                        None
                    })
                })
            })
        }), ({
            let mut j_48: &serde_json::Value = j_34;
            ((*j_48).kin_tag() == 0i64)
        }), ({
            let mut j_49: &serde_json::Value = j_34;
            ((*j_49).kin_tag() == 5i64)
        }), ({
            let mut j_50: &serde_json::Value = j_34;
            ((((*j_50).kin_tag() == 2i64) || ((*j_50).kin_tag() == 3i64)) || ((*j_50).kin_tag() == 4i64))
        }), ({
            let mut j_51: &serde_json::Value = j_34;
            ((*j_51).kin_tag() == 6i64)
        }), ({
            let mut j_52: &serde_json::Value = j_34;
            ((*j_52).kin_tag() == 7i64)
        }))
    }), (if ((*j_0).kin_tag() == 0i64) {
        "null".to_string()
    } else {
        (if ((*j_0).kin_tag() == 1i64) {
            "bool".to_string()
        } else {
            (if ((*j_0).kin_tag() == 5i64) {
                "str".to_string()
            } else {
                (if ((*j_0).kin_tag() == 6i64) {
                    "list".to_string()
                } else {
                    (if ((*j_0).kin_tag() == 7i64) {
                        "map".to_string()
                    } else {
                        "number".to_string()
                    })
                })
            })
        })
    })];
    let mut t_55: Option<&[serde_json::Value]> = (if ((*j_0).kin_tag() == 6i64) {
        let v_54 = &(*(*j_0).List__0());
        Some(&(*v_54)[..])
    } else {
        None
    });
    if t_55.is_some() {
        let mut v_56: &[serde_json::Value] = (*t_55.as_ref().unwrap());
        'w1: for i_57 in 0i64..KinCast::int((*v_56).len()) {
            let mut x_58: &serde_json::Value = &(*v_56)[kin_index(i_57)];
            { let v = ({
                let mut j_59: &serde_json::Value = x_58;
                format!("{:?} {:?} {:?} {:?} {:?} {} {} {} {} {}", &(({
                    let mut j_60: &serde_json::Value = j_59;
                    (if ((*j_60).kin_tag() == 5i64) {
                        let mut s_61: &str = &(*(*j_60).Str__0())[..];
                        Some(s_61)
                    } else {
                        None
                    })
                })), ({
                    let mut j_62: &serde_json::Value = j_59;
                    (if ((*j_62).kin_tag() == 1i64) {
                        let mut x_63: bool = (*j_62).Bool__0();
                        Some(x_63)
                    } else {
                        None
                    })
                }), ({
                    let mut j_64: &serde_json::Value = j_59;
                    (if ((*j_64).kin_tag() == 2i64) {
                        let mut x_65: i64 = (*j_64).Int__0();
                        Some(x_65)
                    } else {
                        None
                    })
                }), ({
                    let mut j_66: &serde_json::Value = j_59;
                    (if (((*j_66).kin_tag() == 2i64) && ({
                        let mut x_67: i64 = (*j_66).Int__0();
                        (x_67 >= 0i64)
                    })) {
                        let mut x_68: i64 = (*j_66).Int__0();
                        Some(x_68)
                    } else {
                        None
                    })
                }), ({
                    let mut j_69: &serde_json::Value = j_59;
                    (if ((*j_69).kin_tag() == 4i64) {
                        let mut x_70: f64 = (*j_69).Num__0();
                        Some(x_70)
                    } else {
                        (if ((*j_69).kin_tag() == 2i64) {
                            let mut x_71: i64 = (*j_69).Int__0();
                            Some(KinCast::wide(x_71))
                        } else {
                            (if ((*j_69).kin_tag() == 3i64) {
                                let mut x_72: i64 = (*j_69).U64__0();
                                Some((KinCast::wide(((((x_72) as u64).wrapping_shr((1i64) as u32) as i64) | (x_72 & 1i64))) * (2.0f64)))
                            } else {
                                None
                            })
                        })
                    })
                }), ({
                    let mut j_73: &serde_json::Value = j_59;
                    ((*j_73).kin_tag() == 0i64)
                }), ({
                    let mut j_74: &serde_json::Value = j_59;
                    ((*j_74).kin_tag() == 5i64)
                }), ({
                    let mut j_75: &serde_json::Value = j_59;
                    ((((*j_75).kin_tag() == 2i64) || ((*j_75).kin_tag() == 3i64)) || ((*j_75).kin_tag() == 4i64))
                }), ({
                    let mut j_76: &serde_json::Value = j_59;
                    ((*j_76).kin_tag() == 6i64)
                }), ({
                    let mut j_77: &serde_json::Value = j_59;
                    ((*j_77).kin_tag() == 7i64)
                }))
            }); out_53.push(v); };
        }
    };
    let mut t_79: Option<&serde_json::Map<String, serde_json::Value>> = (if ((*j_0).kin_tag() == 7i64) {
        let m_78 = &(*(*j_0).Map__0());
        Some(&(*m_78))
    } else {
        None
    });
    if t_79.is_some() {
        let mut m_80: &serde_json::Map<String, serde_json::Value> = (*t_79.as_ref().unwrap());
        let items_82: Vec<(&String, &serde_json::Value)> = (*m_80).iter().collect();
        'w2: for i_81 in 0i64..KinCast::int(items_82.len()) {
            let k_83 = &(*items_82[kin_index(i_81)].0);
            let x_84 = &(*items_82[kin_index(i_81)].1);
            { let v = format!("{}: {}", &(*k_83), &(format!("{:?} {:?} {:?} {:?} {:?} {} {} {} {} {}", &((if ((*x_84).kin_tag() == 5i64) {
                let s_85 = &(*(*x_84).Str__0());
                Some(&(*s_85)[..])
            } else {
                None
            })), (if ((*x_84).kin_tag() == 1i64) {
                let mut x_86: bool = (*x_84).Bool__0();
                Some(x_86)
            } else {
                None
            }), (if ((*x_84).kin_tag() == 2i64) {
                let mut x_87: i64 = (*x_84).Int__0();
                Some(x_87)
            } else {
                None
            }), (if (((*x_84).kin_tag() == 2i64) && ({
                let mut x_88: i64 = (*x_84).Int__0();
                (x_88 >= 0i64)
            })) {
                let mut x_89: i64 = (*x_84).Int__0();
                Some(x_89)
            } else {
                None
            }), (if ((*x_84).kin_tag() == 4i64) {
                let mut x_90: f64 = (*x_84).Num__0();
                Some(x_90)
            } else {
                (if ((*x_84).kin_tag() == 2i64) {
                    let mut x_91: i64 = (*x_84).Int__0();
                    Some(KinCast::wide(x_91))
                } else {
                    (if ((*x_84).kin_tag() == 3i64) {
                        let mut x_92: i64 = (*x_84).U64__0();
                        Some((KinCast::wide(((((x_92) as u64).wrapping_shr((1i64) as u32) as i64) | (x_92 & 1i64))) * (2.0f64)))
                    } else {
                        None
                    })
                })
            }), ((*x_84).kin_tag() == 0i64), ((*x_84).kin_tag() == 5i64), ((((*x_84).kin_tag() == 2i64) || ((*x_84).kin_tag() == 3i64)) || ((*x_84).kin_tag() == 4i64)), ((*x_84).kin_tag() == 6i64), ((*x_84).kin_tag() == 7i64)))); out_53.push(v); };
        }
    };
    kin_join(&out_53, "\n")
}

pub fn told(text_0: &str) -> String {
    let mut j_1: Result<serde_json::Value, String> = serde_json::from_str::<serde_json::Value>(&(*text_0)).map_err(|e| e.to_string());
    let mut t_2: Result<Tool, String> = serde_json::from_str::<Tool>(&(*text_0)).map_err(|e| e.to_string());
    let mut t_5: String = (if (t_2.kin_tag() == 0i64) {
        let t_3 = &(*t_2.Ok__0());
        format!("{}{}", &(serde_json::to_string(&(*t_3)).unwrap()), &(serde_json::to_string(&(serde_json::to_value(&(*t_3)).unwrap())).unwrap()))
    } else {
        let w_4 = &(*t_2.Err__0());
        (*w_4).to_string()
    });
    (if (j_1.kin_tag() == 0i64) {
        let j_6 = &(*j_1.Ok__0());
        format!("{}\n{}\n{}\n{}", &(serde_json::to_string(&(*j_6)).unwrap()), &(serde_json::to_string_pretty(&(*j_6)).unwrap()), &(about(&(*j_6))), &t_5)
    } else {
        let w_7 = &(*j_1.Err__0());
        format!("{}\n{}", &(*w_7), &t_5)
    })
}

pub fn told_all(texts_0: &[String]) -> Vec<String> {
    let mut acc_1: Vec<String> = Vec::with_capacity(kin_index((KinCast::int((*texts_0).len())).saturating_sub(0i64).max(0)));
    'w3: for i_2 in 0i64..KinCast::int((*texts_0).len()) {
        let t_3 = &(*texts_0)[kin_index(i_2)];
        { let v = ({
            let mut j_4: Result<serde_json::Value, String> = serde_json::from_str::<serde_json::Value>(&(*t_3)).map_err(|e| e.to_string());
            let mut t_5: Result<Tool, String> = serde_json::from_str::<Tool>(&(*t_3)).map_err(|e| e.to_string());
            let mut t_8: String = (if (t_5.kin_tag() == 0i64) {
                let t_6 = &(*t_5.Ok__0());
                format!("{}{}", &(serde_json::to_string(&(*t_6)).unwrap()), &(serde_json::to_string(&(serde_json::to_value(&(*t_6)).unwrap())).unwrap()))
            } else {
                let w_7 = &(*t_5.Err__0());
                (*w_7).to_string()
            });
            (if (j_4.kin_tag() == 0i64) {
                let j_9 = &(*j_4.Ok__0());
                format!("{}\n{}\n{}\n{}", &(serde_json::to_string(&(*j_9)).unwrap()), &(serde_json::to_string_pretty(&(*j_9)).unwrap()), &(about(&(*j_9))), &t_8)
            } else {
                let w_10 = &(*j_4.Err__0());
                format!("{}\n{}", &(*w_10), &t_8)
            })
        }); acc_1.push(v); };
    }
    acc_1
}

#[test]
fn loose() {
    let mut d_2: serde_json::Value = ({
        let mut n_0: i64 = 3i64;
        let mut name_1: String = "x".to_string();
        serde_json::Value::Object(vec![("a".to_string(), serde_json::Value::from(n_0),), ("b".to_string(), serde_json::Value::Array(vec![serde_json::Value::from((1.5f64)), serde_json::Value::String(name_1), serde_json::Value::Null, serde_json::Value::Bool(true)]),), ("c".to_string(), serde_json::Value::Object(vec![("d".to_string(), serde_json::Value::Array(vec![serde_json::Value::from(n_0), serde_json::Value::from((n_0).wrapping_add(1i64))]),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>())
    });
    assert!(((serde_json::to_string(&d_2).unwrap())[..] == (*"{\"a\":3,\"b\":[1.5,\"x\",null,true],\"c\":{\"d\":[3,4]}}")[..]), "");
    assert!((((({
        let mut j_50: &serde_json::Value = ({
            let mut j_45: &serde_json::Value = ({
                let mut j_40: &serde_json::Value = ({
                    let mut key_37: String = "c".to_string();
                    let mut t_39: Option<&serde_json::Value> = (if (d_2.kin_tag() == 7i64) {
                        let m_38 = &(*d_2.Map__0());
                        (*m_38).get(&key_37)
                    } else {
                        None
                    });
                    (if t_39.is_some() {
                        (*t_39.as_ref().unwrap())
                    } else {
                        &(*json_null())
                    })
                });
                let mut key_41: String = "d".to_string();
                let mut t_44: Option<&serde_json::Value> = ({
                    let mut j_42: &serde_json::Value = j_40;
                    (if ((*j_42).kin_tag() == 7i64) {
                        let mut m_43: &serde_json::Map<String, serde_json::Value> = &(*(*j_42).Map__0());
                        (*m_43).get(&key_41)
                    } else {
                        None
                    })
                });
                (if t_44.is_some() {
                    (*t_44.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            let mut at_46: i64 = 1i64;
            let mut t_49: Option<&serde_json::Value> = ({
                let mut j_47: &serde_json::Value = j_45;
                (if ((*j_47).kin_tag() == 6i64) {
                    let mut v_48: &[serde_json::Value] = &(*(*j_47).List__0())[..];
                    (if ((at_46 >= 0i64) && (at_46 < KinCast::int((*v_48).len()))) {
                        Some(&(*v_48)[kin_index(at_46)])
                    } else {
                        None
                    })
                } else {
                    None
                })
            });
            (if t_49.is_some() {
                (*t_49.as_ref().unwrap())
            } else {
                &(*json_null())
            })
        });
        (if ((*j_50).kin_tag() == 2i64) {
            let mut x_51: i64 = (*j_50).Int__0();
            Some(x_51)
        } else {
            None
        })
    }) == Some(4i64)) && ({
        let mut j_66: &serde_json::Value = ({
            let mut j_61: &serde_json::Value = ({
                let mut key_58: String = "zz".to_string();
                let mut t_60: Option<&serde_json::Value> = (if (d_2.kin_tag() == 7i64) {
                    let m_59 = &(*d_2.Map__0());
                    (*m_59).get(&key_58)
                } else {
                    None
                });
                (if t_60.is_some() {
                    (*t_60.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            let mut key_62: String = "d".to_string();
            let mut t_65: Option<&serde_json::Value> = ({
                let mut j_63: &serde_json::Value = j_61;
                (if ((*j_63).kin_tag() == 7i64) {
                    let mut m_64: &serde_json::Map<String, serde_json::Value> = &(*(*j_63).Map__0());
                    (*m_64).get(&key_62)
                } else {
                    None
                })
            });
            (if t_65.is_some() {
                (*t_65.as_ref().unwrap())
            } else {
                &(*json_null())
            })
        });
        ((*j_66).kin_tag() == 0i64)
    })) && (KinCast::int((*({
        let mut t_75: Option<&[serde_json::Value]> = ({
            let mut j_73: &serde_json::Value = ({
                let mut key_70: String = "b".to_string();
                let mut t_72: Option<&serde_json::Value> = (if (d_2.kin_tag() == 7i64) {
                    let m_71 = &(*d_2.Map__0());
                    (*m_71).get(&key_70)
                } else {
                    None
                });
                (if t_72.is_some() {
                    (*t_72.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            (if ((*j_73).kin_tag() == 6i64) {
                let mut v_74: &[serde_json::Value] = &(*(*j_73).List__0())[..];
                Some(v_74)
            } else {
                None
            })
        });
        (*t_75.as_ref().unwrap())
    })).len()) == 4i64)), "");
    assert!(((d_2 == (({
        let mut n_76: i64 = 3i64;
        let mut name_77: String = "x".to_string();
        serde_json::Value::Object(vec![("a".to_string(), serde_json::Value::from(n_76),), ("b".to_string(), serde_json::Value::Array(vec![serde_json::Value::from((1.5f64)), serde_json::Value::String(name_77), serde_json::Value::Null, serde_json::Value::Bool(true)]),), ("c".to_string(), serde_json::Value::Object(vec![("d".to_string(), serde_json::Value::Array(vec![serde_json::Value::from(n_76), serde_json::Value::from((n_76).wrapping_add(1i64))]),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>())
    }))) && (d_2 != (({
        let mut n_78: i64 = 4i64;
        let mut name_79: String = "x".to_string();
        serde_json::Value::Object(vec![("a".to_string(), serde_json::Value::from(n_78),), ("b".to_string(), serde_json::Value::Array(vec![serde_json::Value::from((1.5f64)), serde_json::Value::String(name_79), serde_json::Value::Null, serde_json::Value::Bool(true)]),), ("c".to_string(), serde_json::Value::Object(vec![("d".to_string(), serde_json::Value::Array(vec![serde_json::Value::from(n_78), serde_json::Value::from((n_78).wrapping_add(1i64))]),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>())
    })))), "");
    assert!((((*({
        let mut t_88: Option<&str> = ({
            let mut j_86: &serde_json::Value = ({
                let mut key_83: String = "title".to_string();
                let mut t_85: Option<&serde_json::Value> = (if (d_2.kin_tag() == 7i64) {
                    let m_84 = &(*d_2.Map__0());
                    (*m_84).get(&key_83)
                } else {
                    None
                });
                (if t_85.is_some() {
                    (*t_85.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            (if ((*j_86).kin_tag() == 5i64) {
                let mut s_87: &str = &(*(*j_86).Str__0())[..];
                Some(s_87)
            } else {
                None
            })
        });
        (if t_88.is_some() {
            (*t_88.as_ref().unwrap())
        } else {
            "no title"
        })
    }))[..] == (*"no title")[..]) && ((*title(&(serde_json::Value::Object(vec![("title".to_string(), serde_json::Value::String("t".to_string()),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()))))[..] == (*"t")[..])), "");
    let mut j_89: Result<serde_json::Value, String> = serde_json::from_str::<serde_json::Value>("{\"who\": \"me\", \"n\": [1, 18446744073709551615, 2.5e3]}").map_err(|e| e.to_string());
    let mut j_90: serde_json::Value = ({
        assert!((j_89.kin_tag() == 0i64), " Err={:?}", (*j_89.Err__0()).to_string());
        (*j_89.Ok__0()).clone()
    });
    assert!(((serde_json::to_string(&j_90).unwrap())[..] == (*"{\"n\":[1,18446744073709551615,2500.0],\"who\":\"me\"}")[..]), "");
    assert!((((({
        let mut j_105: &serde_json::Value = ({
            let mut j_100: &serde_json::Value = ({
                let mut key_97: String = "n".to_string();
                let mut t_99: Option<&serde_json::Value> = (if (j_90.kin_tag() == 7i64) {
                    let m_98 = &(*j_90.Map__0());
                    (*m_98).get(&key_97)
                } else {
                    None
                });
                (if t_99.is_some() {
                    (*t_99.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            let mut at_101: i64 = 1i64;
            let mut t_104: Option<&serde_json::Value> = ({
                let mut j_102: &serde_json::Value = j_100;
                (if ((*j_102).kin_tag() == 6i64) {
                    let mut v_103: &[serde_json::Value] = &(*(*j_102).List__0())[..];
                    (if ((at_101 >= 0i64) && (at_101 < KinCast::int((*v_103).len()))) {
                        Some(&(*v_103)[kin_index(at_101)])
                    } else {
                        None
                    })
                } else {
                    None
                })
            });
            (if t_104.is_some() {
                (*t_104.as_ref().unwrap())
            } else {
                &(*json_null())
            })
        });
        (if ((*j_105).kin_tag() == 4i64) {
            let mut x_106: f64 = (*j_105).Num__0();
            Some(x_106)
        } else {
            (if ((*j_105).kin_tag() == 2i64) {
                let mut x_107: i64 = (*j_105).Int__0();
                Some(KinCast::wide(x_107))
            } else {
                (if ((*j_105).kin_tag() == 3i64) {
                    let mut x_108: i64 = (*j_105).U64__0();
                    Some((KinCast::wide(((((x_108) as u64).wrapping_shr((1i64) as u32) as i64) | (x_108 & 1i64))) * (2.0f64)))
                } else {
                    None
                })
            })
        })
    }) == Some((1.8446744073709552e19f64))) && ((('b59: {
        let mut s_119: &str = ({
            let mut t_117: Option<&str> = ({
                let mut j_115: &serde_json::Value = ({
                    let mut key_112: String = "who".to_string();
                    let mut t_114: Option<&serde_json::Value> = (if (j_90.kin_tag() == 7i64) {
                        let m_113 = &(*j_90.Map__0());
                        (*m_113).get(&key_112)
                    } else {
                        None
                    });
                    (if t_114.is_some() {
                        (*t_114.as_ref().unwrap())
                    } else {
                        &(*json_null())
                    })
                });
                (if ((*j_115).kin_tag() == 5i64) {
                    let mut s_116: &str = &(*(*j_115).Str__0())[..];
                    Some(s_116)
                } else {
                    None
                })
            });
            (if t_117.is_some() {
                let mut got_118: &str = (*t_117.as_ref().unwrap());
                got_118
            } else {
                break 'b59 Result::Err("no who".to_string());
            })
        });
        Result::Ok(format!("{} {}", s_119, ({
            let mut t_136: Option<i64> = ({
                let mut j_134: &serde_json::Value = ({
                    let mut j_129: &serde_json::Value = ({
                        let mut key_126: String = "n".to_string();
                        let mut t_128: Option<&serde_json::Value> = (if (j_90.kin_tag() == 7i64) {
                            let m_127 = &(*j_90.Map__0());
                            (*m_127).get(&key_126)
                        } else {
                            None
                        });
                        (if t_128.is_some() {
                            (*t_128.as_ref().unwrap())
                        } else {
                            &(*json_null())
                        })
                    });
                    let mut at_130: i64 = 1i64;
                    let mut t_133: Option<&serde_json::Value> = ({
                        let mut j_131: &serde_json::Value = j_129;
                        (if ((*j_131).kin_tag() == 6i64) {
                            let mut v_132: &[serde_json::Value] = &(*(*j_131).List__0())[..];
                            (if ((at_130 >= 0i64) && (at_130 < KinCast::int((*v_132).len()))) {
                                Some(&(*v_132)[kin_index(at_130)])
                            } else {
                                None
                            })
                        } else {
                            None
                        })
                    });
                    (if t_133.is_some() {
                        (*t_133.as_ref().unwrap())
                    } else {
                        &(*json_null())
                    })
                });
                (if ((*j_134).kin_tag() == 2i64) {
                    let mut x_135: i64 = (*j_134).Int__0();
                    Some(x_135)
                } else {
                    None
                })
            });
            (if t_136.is_some() {
                (*t_136.as_ref().unwrap())
            } else {
                (-1i64)
            })
        })))
    })) == (Result::Ok("me -1".to_string())))) && ((('b74: {
        let mut s_147: &str = ({
            let mut t_145: Option<&str> = ({
                let mut j_143: &serde_json::Value = ({
                    let mut key_140: String = "who".to_string();
                    let mut t_142: Option<&serde_json::Value> = (if (d_2.kin_tag() == 7i64) {
                        let m_141 = &(*d_2.Map__0());
                        (*m_141).get(&key_140)
                    } else {
                        None
                    });
                    (if t_142.is_some() {
                        (*t_142.as_ref().unwrap())
                    } else {
                        &(*json_null())
                    })
                });
                (if ((*j_143).kin_tag() == 5i64) {
                    let mut s_144: &str = &(*(*j_143).Str__0())[..];
                    Some(s_144)
                } else {
                    None
                })
            });
            (if t_145.is_some() {
                let mut got_146: &str = (*t_145.as_ref().unwrap());
                got_146
            } else {
                break 'b74 Result::Err("no who".to_string());
            })
        });
        Result::Ok(format!("{} {}", s_147, ({
            let mut t_164: Option<i64> = ({
                let mut j_162: &serde_json::Value = ({
                    let mut j_157: &serde_json::Value = ({
                        let mut key_154: String = "n".to_string();
                        let mut t_156: Option<&serde_json::Value> = (if (d_2.kin_tag() == 7i64) {
                            let m_155 = &(*d_2.Map__0());
                            (*m_155).get(&key_154)
                        } else {
                            None
                        });
                        (if t_156.is_some() {
                            (*t_156.as_ref().unwrap())
                        } else {
                            &(*json_null())
                        })
                    });
                    let mut at_158: i64 = 1i64;
                    let mut t_161: Option<&serde_json::Value> = ({
                        let mut j_159: &serde_json::Value = j_157;
                        (if ((*j_159).kin_tag() == 6i64) {
                            let mut v_160: &[serde_json::Value] = &(*(*j_159).List__0())[..];
                            (if ((at_158 >= 0i64) && (at_158 < KinCast::int((*v_160).len()))) {
                                Some(&(*v_160)[kin_index(at_158)])
                            } else {
                                None
                            })
                        } else {
                            None
                        })
                    });
                    (if t_161.is_some() {
                        (*t_161.as_ref().unwrap())
                    } else {
                        &(*json_null())
                    })
                });
                (if ((*j_162).kin_tag() == 2i64) {
                    let mut x_163: i64 = (*j_162).Int__0();
                    Some(x_163)
                } else {
                    None
                })
            });
            (if t_164.is_some() {
                (*t_164.as_ref().unwrap())
            } else {
                (-1i64)
            })
        })))
    })) == (Result::Err("no who".to_string())))), "");
}

#[test]
fn shapes_and_loose_ones() {
    let mut t_0: Result<Tool, String> = serde_json::from_str::<Tool>("{\"name\": \"a\", \"more\": [1, {\"b\": null}]}").map_err(|e| e.to_string());
    let mut t_1: Tool = ({
        assert!((t_0.kin_tag() == 0i64), " Err={:?}", (*t_0.Err__0()).to_string());
        (*t_0.Ok__0()).clone()
    });
    assert!((({
        let mut j_19: &serde_json::Value = ({
            let mut j_14: &serde_json::Value = ({
                let j_10 = &t_1.more;
                let mut at_11: i64 = 1i64;
                let mut t_13: Option<&serde_json::Value> = (if ((*j_10).kin_tag() == 6i64) {
                    let v_12 = &(*(*j_10).List__0());
                    (if ((at_11 >= 0i64) && (at_11 < KinCast::int((*v_12).len()))) {
                        Some(&(*v_12)[kin_index(at_11)])
                    } else {
                        None
                    })
                } else {
                    None
                });
                (if t_13.is_some() {
                    (*t_13.as_ref().unwrap())
                } else {
                    &(*json_null())
                })
            });
            let mut key_15: String = "b".to_string();
            let mut t_18: Option<&serde_json::Value> = ({
                let mut j_16: &serde_json::Value = j_14;
                (if ((*j_16).kin_tag() == 7i64) {
                    let mut m_17: &serde_json::Map<String, serde_json::Value> = &(*(*j_16).Map__0());
                    (*m_17).get(&key_15)
                } else {
                    None
                })
            });
            (if t_18.is_some() {
                (*t_18.as_ref().unwrap())
            } else {
                &(*json_null())
            })
        });
        ((*j_19).kin_tag() == 0i64)
    }) && (t_1.size == (None))), "");
    let mut again_20: Result<Tool, String> = <Tool as serde::Deserialize>::deserialize(&(serde_json::to_value(&t_1).unwrap())).map_err(|e: serde_json::Error| e.to_string());
    assert!(((({
        assert!((again_20.kin_tag() == 0i64), " Err={:?}", (*again_20.Err__0()).to_string());
        (*again_20.Ok__0()).clone()
    })) == t_1), "");
    assert!(((serde_json::to_value(&(vec![1i64, 2i64])).unwrap()) == (serde_json::Value::Array(vec![serde_json::Value::from(1i64), serde_json::Value::from(2i64)]))), "");
    let mut wrong_21: Result<Tool, String> = <Tool as serde::Deserialize>::deserialize(&(serde_json::Value::Object(vec![("name".to_string(), serde_json::Value::from(3i64),)].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()))).map_err(|e: serde_json::Error| e.to_string());
    assert!((wrong_21 != (Result::Ok(t_1.clone()))), "");
}

pub fn Tool__more() -> &'static serde_json::Value {
    static V: OnceLock<serde_json::Value> = OnceLock::new();
    V.get_or_init(|| {
        serde_json::Value::Object(serde_json::Map::<String, serde_json::Value>::new())
    })
}

fn kin_join(v: &[String], by: &str) -> String { v.join(by) }

trait KinTried<T, E> { fn kin_tag(&self) -> i64; fn Ok__0(&self) -> &T; fn Err__0(&self) -> &E; }
impl<T, E> KinTried<T, E> for Result<T, E> {
    #[inline(always)] fn kin_tag(&self) -> i64 { self.is_err() as i64 }
    #[inline(always)] fn Ok__0(&self) -> &T { match self { Ok(x) => x, _ => unreachable!() } }
    #[inline(always)] fn Err__0(&self) -> &E { match self { Err(x) => x, _ => unreachable!() } }
}

trait KinJson { fn kin_tag(&self) -> i64; fn Bool__0(&self) -> bool; fn Int__0(&self) -> i64; fn U64__0(&self) -> i64; fn Num__0(&self) -> f64; fn Str__0(&self) -> &String; fn List__0(&self) -> &Vec<serde_json::Value>; fn Map__0(&self) -> &serde_json::Map<String, serde_json::Value>; }
impl KinJson for serde_json::Value {
    fn kin_tag(&self) -> i64 {
        use serde_json::Value as V;
        match self { V::Null => 0, V::Bool(_) => 1, V::Number(n) => if n.is_i64() { 2 } else if n.is_u64() { 3 } else { 4 }, V::String(_) => 5, V::Array(_) => 6, V::Object(_) => 7 }
    }
    fn Bool__0(&self) -> bool { self.as_bool().unwrap() }
    fn Int__0(&self) -> i64 { self.as_i64().unwrap() }
    fn U64__0(&self) -> i64 { self.as_u64().unwrap() as i64 }
    fn Num__0(&self) -> f64 { self.as_f64().unwrap() }
    fn Str__0(&self) -> &String { match self { serde_json::Value::String(x) => x, _ => unreachable!() } }
    fn List__0(&self) -> &Vec<serde_json::Value> { match self { serde_json::Value::Array(x) => x, _ => unreachable!() } }
    fn Map__0(&self) -> &serde_json::Map<String, serde_json::Value> { match self { serde_json::Value::Object(x) => x, _ => unreachable!() } }
}
