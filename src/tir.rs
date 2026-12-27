//! The tree with every type resolved. Both machine code and exported Rust come from it.
use crate::syntax::{Op, Pos};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Unit,
    /// A place that never comes back: after return, break, continue
    Never,
    Bool,
    Int,
    Small(Small),
    F32,
    F64,
    V2,
    V3,
    Str,
    List(Box<Type>),
    Opt(Box<Type>),
    Tuple(Vec<Type>),
    Shape(usize),
    /// `[T; n]`: lies in one piece where it is held, without memory of its own
    Array(Box<Type>, usize),
    /// `map<K, V>`, always in the order of its keys. `set<K>` is one whose values are nothing
    Map(Box<Type>, Box<Type>),
    /// `&T`: the way to something that lies elsewhere. Never `&` of a type that fits in registers. Machine code holds the thing
    /// itself without what its lists hold (`erase`)
    Ref(Box<Type>),
    /// `Arc<T>`: a value that many hold without a copy. Machine code only sees `T`, since nobody can tell the difference
    Arc(Box<Type>),
}

/// Integers of fewer bits than `int`. Registers hold them in their own width; in memory each takes 4 bytes, filled up with zeros
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Small {
    U8,
    U16,
    U32,
    I32,
}

impl Small {
    pub const ALL: [Small; 4] = [Small::U8, Small::U16, Small::U32, Small::I32];
    pub fn name(self) -> &'static str {
        match self {
            Small::U8 => "u8",
            Small::U16 => "u16",
            Small::U32 => "u32",
            Small::I32 => "i32",
        }
    }
    pub fn named(n: &str) -> Option<Small> {
        Small::ALL.into_iter().find(|s| s.name() == n)
    }
    /// The smallest and the largest value
    pub fn ends(self) -> (i64, i64) {
        match self {
            Small::U8 => (0, 0xff),
            Small::U16 => (0, 0xffff),
            Small::U32 => (0, 0xffff_ffff),
            Small::I32 => (i64::from(i32::MIN), i64::from(i32::MAX)),
        }
    }
    /// Keeps the lowest bits
    pub fn wrap(self, x: i64) -> i64 {
        if self == Small::I32 { i64::from(x as i32) } else { x & self.ends().1 }
    }
    /// The conversion to this type
    pub fn math(self) -> Math {
        match self {
            Small::U8 => Math::U8,
            Small::U16 => Math::U16,
            Small::U32 => Math::U32,
            Small::I32 => Math::I32,
        }
    }
}

/// A shape: names and types of its fields.
#[derive(Clone, Debug)]
pub struct Shape {
    pub name: String,
    pub fields: Vec<(String, Type)>,
    /// Used when the field is not written. Kept as the tree that was read.
    pub defaults: Vec<Option<crate::syntax::Expr>>,
    /// A choice is a shape whose first field is the number of the alternative. It is named after all alternatives, so that code that
    /// reads it changes with them. The fields of all alternatives follow, as `Alternative.field`; those not in use are zero
    pub choice: Vec<Alt>,
    /// It is written `as data`: files hold it
    pub form: Option<Form>,
    /// `as rust "path"`: the type of a Rust crate that exported Rust uses in its place
    pub rust: Option<String>,
}

/// How a shape stands in a file
#[derive(Clone, Debug)]
pub struct Form {
    pub open: bool,
    pub tag: Option<String>,
    /// The name of each field, and of each alternative
    pub keys: Vec<String>,
    pub alts: Vec<String>,
    /// The fields not written while they are at their default
    pub omit: Vec<bool>,
}

/// One alternative of a choice
#[derive(Clone, Debug)]
pub struct Alt {
    pub name: String,
    /// Its fields are written `(..)`
    pub tuple: bool,
    /// Its fields among those of the shape
    pub fields: std::ops::Range<usize>,
}

impl Shape {
    /// A shape that holds only the number of an outside thing: `value Head { outside: int, }`
    /// The name of field `k` of an alternative, without that of the alternative
    pub fn short(&self, k: usize) -> &str {
        self.fields[k].0.rsplit('.').next().unwrap()
    }
    /// `T!` or `Result<T, E>`: the answer or why there is none
    pub fn tried(&self) -> bool {
        self.name.ends_with('!') || self.name.starts_with("Result<")
    }
    /// Text of a file whose shape is not known: `std.kin` has it
    pub fn json(&self) -> bool {
        self.name == "Json"
    }
    pub fn opaque(&self) -> bool {
        self.fields.len() == 1 && self.fields[0].0 == "outside" && self.fields[0].1 == Type::Int
    }
}

pub type Id = usize;

/// The name of the list behind `par(a, b)`. Exported Rust gives each part a thread instead
pub const SIDES: &str = "par!";

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: Type,
    /// It is passed as `&mut` somewhere, so it needs a place
    pub addressed: bool,
    /// Refers directly to the place of another value. The second says whether it can be changed
    pub alias: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct E {
    pub ty: Type,
    pub k: K,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Math {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Exp,
    Exp2,
    Ln1p,
    Log2,
    ExpM1,
    Ln,
    Sqrt,
    Abs,
    Floor,
    Ceil,
    Round,
    Trunc,
    Signum,
    Fract,
    Atan2,
    Powf,
    Powi,
    Hypot,
    RemEuclid,
    Min,
    Max,
    Finite,
    F32,
    F64,
    Int,
    IntMin,
    IntMax,
    IntAbs,
    IntRemEuclid,
    FloatBits,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    /// Fills the empty place with 0
    Shr,
    TrailingZeros,
    ReverseBits,
    U8,
    U16,
    U32,
    I32,
    /// The `f32` that has these bits
    FromBits,
}

/// Where the expression filling a field came from: written in the text, a default, or copied from `..base`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Given,
    Default,
    Base,
}

#[derive(Clone, Debug)]
pub enum K {
    F(f32),
    D(f64),
    I(i64),
    B(bool),
    S(String),
    Local(Id),
    Field(Box<E>, usize),
    /// One field of a v2 or v3
    Comp(Box<E>, usize),
    CompAt(Box<E>, Box<E>, Pos),
    At(Box<E>, Box<E>, Pos),
    Slice(Box<E>, Option<Box<E>>, Option<Box<E>>, Pos),
    /// Vectors and numbers can be mixed. And, Or evaluate only what they need
    Bin(Op, Box<E>, Box<E>, Pos),
    Neg(Box<E>),
    Not(Box<E>),
    Math(Math, Vec<E>),
    Call(usize, Vec<E>),
    /// Passes the caller's place
    Mut(Box<E>),
    /// In field order. The second says where each expression came from
    Shape(Vec<E>, Vec<From>),
    Tuple(Vec<E>),
    Vec(Vec<E>),
    List(Vec<E>),
    Fill(Box<E>, Box<E>),
    None,
    Some(Box<E>),
    IsSome(Box<E>),
    Unwrap(Box<E>, Pos),
    If(Box<E>, Box<E>, Box<E>),
    /// If there is a label, `Leave` carries the value out
    Block(Option<usize>, Vec<S>, Option<Box<E>>),
    Len(Box<E>),
    Push(Box<E>, Box<E>),
    Append(Box<E>, Box<E>),
    Truncate(Box<E>, Box<E>),
    Reverse(Box<E>),
    /// Orders by the second list (numbers), smallest first. Ties keep their order
    SortBy(Box<E>, Box<E>),
    /// Copies anew, including the lists inside
    Copy(Box<E>),
    /// Starts a random number generator from a seed and a stream
    Rng(Box<E>, Box<E>),
    Rand(Box<E>),
    /// The value or the text, then the defaults that `serial::given` lists
    Data(Data, Vec<E>),
    /// What strings can do, by the number of a line in `text::OPS`
    Text(usize, Vec<E>),
    /// `format!`: the text with `{}` in Rust's words, and what goes there
    Format(String, Vec<E>),
    /// `m[k]` of a map. A place
    Key(Box<E>, Box<E>, Pos),
    Map(Keyed, Vec<E>),
    /// `&x`
    Lend(Box<E>, Pos),
    /// What a `&T` or an `Arc<T>` leads to
    Deref(Box<E>),
    /// Puts a value into an `Arc<T>`
    Share(Box<E>),
}

/// What is done with a map or a set
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Keyed {
    /// Made from a list of `(key, value)`, or of keys. Of two with the same key the later one stays
    Of,
    /// The value, if the key is there
    Get,
    Has,
    /// Puts a value. Says whether the key is new. This and the two below change the first
    Insert,
    /// Puts a value unless the key is there
    OrInsert,
    /// The value, or for a set whether it was there
    Remove,
    /// The list of `(key, value)`, or of keys, in order. Only a loop makes it, and exported Rust only refers to them
    Items,
}

/// Between values and the text of a file
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Data {
    ReadJson,
    ReadToml,
    WriteJson,
    WriteJsonPretty,
    WriteToml,
    /// Any value for files as a `Json`, and back
    ToJson,
    FromJson,
}
impl Data {
    pub fn named(n: &str) -> Option<Data> {
        Some(match n {
            "read_json" => Data::ReadJson,
            "read_toml" => Data::ReadToml,
            "write_json" => Data::WriteJson,
            "write_json_pretty" => Data::WriteJsonPretty,
            "write_toml" => Data::WriteToml,
            "to_json" => Data::ToJson,
            "from_json" => Data::FromJson,
            _ => return None,
        })
    }
    pub fn reads(self) -> bool {
        matches!(self, Data::ReadJson | Data::ReadToml | Data::FromJson)
    }
}

#[derive(Clone, Debug)]
pub enum S {
    Let(Id, E),
    Set(E, E),
    /// i, start, end (excluded), body
    Range(Id, E, E, Vec<S>),
    While(E, Vec<S>),
    Break,
    Continue,
    Return(Option<E>),
    Leave(usize, Option<E>),
    Expr(E),
    /// condition, values to show on failure, place, message
    Must(E, Vec<(String, E)>, Pos, Option<String>),
    /// The place in the text of what follows. Written only for `kin slow`
    Line(Pos),
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    /// It uses files or the clock, itself or through an act. Never kept in the store
    pub act: bool,
    pub pos: Pos,
    pub params: Vec<(Id, bool)>,
    pub ret: Type,
    /// Keeps its answers in the store even when called inside a loop
    pub kept: bool,
    /// Exported Rust remembers up to this many answers
    pub places: Option<i64>,
    pub locals: Vec<Local>,
    /// Loops marked `for par`: the counter and the list being made. Nothing in the body changes anything outside it
    pub pars: Vec<(Id, Id)>,
    /// Counters of the loops that could be marked `for par`. Filled only for `kin slow`
    pub could: Vec<Id>,
    /// Counters of the loops marked `for unroll`, which only a shader heeds
    pub unroll: Vec<Id>,
    pub body: Option<E>,
}

impl Type {
    /// Types that can be spread over registers
    pub fn flat(&self) -> bool {
        match self {
            Type::List(_) | Type::Shape(_) | Type::Array(..) | Type::Str | Type::Map(..) | Type::Ref(_) | Type::Arc(_) => false,
            Type::Opt(t) => t.flat(),
            Type::Tuple(v) => v.iter().all(Type::flat),
            _ => true,
        }
    }
    /// Types with no list, string or map inside, for which copying the bytes is enough
    pub fn plain(&self, shapes: &[Shape]) -> bool {
        match self {
            Type::List(_) | Type::Str | Type::Map(..) | Type::Ref(_) | Type::Arc(_) => false,
            Type::Shape(i) => shapes[*i].fields.iter().all(|f| f.1.plain(shapes)),
            Type::Opt(t) | Type::Array(t, _) => t.plain(shapes),
            Type::Tuple(v) => v.iter().all(|t| t.plain(shapes)),
            _ => true,
        }
    }
    /// Whether `f` holds for this type or one inside it
    pub fn any(&self, shapes: &[Shape], f: &impl Fn(&Type) -> bool) -> bool {
        fn look(t: &Type, shapes: &[Shape], f: &impl Fn(&Type) -> bool, seen: &mut Vec<usize>) -> bool {
            f(t) || match t {
                Type::List(t) | Type::Opt(t) | Type::Array(t, _) | Type::Ref(t) | Type::Arc(t) => look(t, shapes, f, seen),
                Type::Tuple(v) => v.iter().any(|t| look(t, shapes, f, seen)),
                Type::Map(k, v) => look(k, shapes, f, seen) || look(v, shapes, f, seen),
                Type::Shape(i) if !seen.contains(i) => {
                    seen.push(*i);
                    shapes[*i].fields.iter().any(|x| look(&x.1, shapes, f, seen))
                }
                _ => false,
            }
        }
        look(self, shapes, f, &mut Vec::new())
    }
    /// Whether there is an outside thing inside
    pub fn outside(&self, shapes: &[Shape]) -> bool {
        self.any(shapes, &|t| matches!(t, Type::Shape(i) if shapes[*i].opaque()))
    }
    /// Whether there is a `&T` inside
    pub fn borrows(&self, shapes: &[Shape]) -> bool {
        self.any(shapes, &|t| matches!(t, Type::Ref(_)))
    }
    /// Whether there is a `Json` inside
    pub fn loose(&self, shapes: &[Shape]) -> bool {
        self.any(shapes, &|t| matches!(t, Type::Shape(i) if shapes[*i].json()))
    }
    pub fn say(&self, shapes: &[Shape]) -> String {
        match self {
            Type::Unit => "()".into(),
            Type::Never => "nothing".into(),
            Type::Bool => "bool".into(),
            Type::Int => "int".into(),
            Type::Small(s) => s.name().into(),
            Type::F32 => "f32".into(),
            Type::F64 => "f64".into(),
            Type::V2 => "v2".into(),
            Type::V3 => "v3".into(),
            Type::Str => "str".into(),
            Type::List(t) => format!("[{}]", t.say(shapes)),
            Type::Array(t, n) => format!("[{}; {n}]", t.say(shapes)),
            Type::Opt(t) => format!("{}?", t.say(shapes)),
            Type::Tuple(v) => format!("({})", v.iter().map(|t| t.say(shapes)).collect::<Vec<_>>().join(", ")),
            Type::Map(k, v) if **v == Type::Unit => format!("set<{}>", k.say(shapes)),
            Type::Map(k, v) => format!("map<{}, {}>", k.say(shapes), v.say(shapes)),
            Type::Shape(i) => shapes[*i].name.clone(),
            Type::Ref(t) if matches!(**t, Type::Opt(_)) => format!("&({})", t.say(shapes)),
            Type::Ref(t) => format!("&{}", t.say(shapes)),
            Type::Arc(t) => format!("Arc<{}>", t.say(shapes)),
        }
    }
    /// What a map gives one by one: `(key, value)`, or the key of a set
    pub fn pair(&self) -> Type {
        let Type::Map(k, v) = self else { unreachable!("not a map: {self:?}") };
        if **v == Type::Unit { (**k).clone() } else { Type::Tuple(vec![(**k).clone(), (**v).clone()]) }
    }
    /// Whether it can be a key: it has an order, and equal ones are the same
    pub fn keyed(&self, shapes: &[Shape]) -> bool {
        match self {
            Type::Bool | Type::Int | Type::Small(_) | Type::Str => true,
            Type::Opt(t) | Type::Array(t, _) | Type::Ref(t) | Type::Arc(t) => t.keyed(shapes),
            Type::Tuple(v) => v.iter().all(|t| t.keyed(shapes)),
            Type::Shape(i) => !shapes[*i].opaque() && shapes[*i].fields.iter().all(|f| f.1.keyed(shapes)),
            _ => false,
        }
    }
    /// A whole number of any width
    pub fn whole(&self) -> bool {
        matches!(self, Type::Int | Type::Small(_))
    }
    /// The smallest and the largest value of a whole number
    pub fn ends(&self) -> (i64, i64) {
        if let Type::Small(s) = self { s.ends() } else { (i64::MIN, i64::MAX) }
    }
    /// The type of the items of a list or an array
    pub fn item(&self) -> Option<&Type> {
        if let Type::List(t) | Type::Array(t, _) = self { Some(t) } else { None }
    }
    pub fn parts(&self) -> usize {
        match self {
            Type::V2 => 2,
            Type::V3 => 3,
            _ => 1,
        }
    }
}

impl E {
    pub fn new(ty: Type, k: K) -> E {
        E { ty, k }
    }
    pub fn unit() -> E {
        E::new(Type::Unit, K::Block(None, Vec::new(), None))
    }
    pub fn local(ty: &Type, id: Id) -> E {
        E::new(ty.clone(), K::Local(id))
    }
    /// Whether the expression refers to a place rather than giving a value
    pub fn place(&self) -> bool {
        match &self.k {
            // what a `&T` leads to lies somewhere, however the `&T` was made
            K::Local(_) | K::Deref(_) => true,
            // a value without parameters is computed once and everyone reads the same place
            K::Call(_, v) => v.is_empty() && e_reads(&self.ty),
            K::Field(e, _) | K::Comp(e, _) | K::At(e, ..) | K::CompAt(e, ..) | K::Unwrap(e, _) | K::Key(e, ..) => e.place(),
            _ => false,
        }
    }
    /// The place that this expression itself changes
    pub fn changed(&self) -> Option<&E> {
        match &self.k {
            K::Mut(a) | K::Push(a, _) | K::Append(a, _) | K::Truncate(a, _) | K::Reverse(a) | K::SortBy(a, _) | K::Rand(a) => Some(if let K::Mut(b) = &a.k { b } else { a }),
            K::Map(Keyed::Insert | Keyed::OrInsert | Keyed::Remove, v) => v.first(),
            _ => None,
        }
    }
    /// Whether the way to it goes through a `&T`
    pub fn through(&self) -> bool {
        match &self.k {
            K::Deref(_) => true,
            K::Field(e, _) | K::Comp(e, _) | K::At(e, ..) | K::CompAt(e, ..) | K::Unwrap(e, _) | K::Key(e, ..) => e.through(),
            _ => false,
        }
    }
    pub fn root(&self) -> Option<Id> {
        match &self.k {
            K::Local(i) => Some(*i),
            K::Field(e, _) | K::Comp(e, _) | K::At(e, ..) | K::CompAt(e, ..) | K::Unwrap(e, _) | K::Key(e, ..) => e.root(),
            _ => None,
        }
    }
}

fn e_reads(t: &Type) -> bool {
    !matches!(t, Type::Unit | Type::Never)
}

/// What machine code is made from: a `&T` is a `T` whose lists lie where they lay. `crate::lend` has made sure that nothing changes
/// them while it is used, and `own` that a copy is taken where a `T` is wanted
pub fn erase(shapes: &mut [Shape], funcs: &mut [Func]) {
    fn ty(t: &mut Type) {
        match t {
            Type::Ref(x) | Type::Arc(x) => {
                *t = std::mem::replace(x, Type::Unit);
                ty(t);
            }
            Type::List(t) | Type::Opt(t) | Type::Array(t, _) => ty(t),
            Type::Map(k, v) => {
                ty(k);
                ty(v);
            }
            Type::Tuple(v) => v.iter_mut().for_each(ty),
            _ => {}
        }
    }
    fn ex(e: &mut E) {
        while let K::Lend(x, _) | K::Deref(x) | K::Share(x) = &mut e.k {
            *e = std::mem::replace(x, E::new(Type::Unit, K::None));
        }
        ty(&mut e.ty);
        match &mut e.k {
            K::F(_) | K::D(_) | K::I(_) | K::B(_) | K::S(_) | K::Local(_) | K::None => {}
            K::Field(a, _) | K::Comp(a, _) | K::Neg(a) | K::Not(a) | K::Mut(a) | K::Some(a) | K::IsSome(a) | K::Unwrap(a, _) | K::Len(a) | K::Reverse(a) | K::Copy(a) | K::Rand(a) | K::Lend(a, _) | K::Deref(a) | K::Share(a) => ex(a),
            K::CompAt(a, b, _) | K::At(a, b, _) | K::Key(a, b, _) | K::Bin(_, a, b, _) | K::Fill(a, b) | K::Push(a, b) | K::Append(a, b) | K::Truncate(a, b) | K::SortBy(a, b) | K::Rng(a, b) => {
                ex(a);
                ex(b);
            }
            K::Slice(a, i, j, _) => {
                ex(a);
                i.iter_mut().chain(j).for_each(|e| ex(e));
            }
            K::Math(_, v) | K::Call(_, v) | K::Shape(v, _) | K::Tuple(v) | K::Vec(v) | K::List(v) | K::Data(_, v) | K::Text(_, v) | K::Format(_, v) | K::Map(_, v) => v.iter_mut().for_each(ex),
            K::If(a, b, c) => [a, b, c].into_iter().for_each(|e| ex(e)),
            K::Block(_, v, l) => {
                v.iter_mut().for_each(st);
                l.iter_mut().for_each(|e| ex(e));
            }
        }
    }
    fn st(s: &mut S) {
        match s {
            S::Let(_, e) | S::Expr(e) => ex(e),
            S::Set(a, b) => {
                ex(a);
                ex(b);
            }
            S::Range(_, a, b, v) => {
                ex(a);
                ex(b);
                v.iter_mut().for_each(st);
            }
            S::While(a, v) => {
                ex(a);
                v.iter_mut().for_each(st);
            }
            S::Return(e) | S::Leave(_, e) => e.iter_mut().for_each(ex),
            S::Must(e, v, ..) => {
                ex(e);
                v.iter_mut().for_each(|x| ex(&mut x.1));
            }
            S::Break | S::Continue | S::Line(_) => {}
        }
    }
    shapes.iter_mut().flat_map(|s| &mut s.fields).for_each(|f| ty(&mut f.1));
    for f in funcs {
        ty(&mut f.ret);
        f.locals.iter_mut().for_each(|l| ty(&mut l.ty));
        f.body.iter_mut().for_each(ex);
    }
}
