//! The tree with every type resolved. Both machine code and exported Rust come from it.
use crate::syntax::{Op, Pos};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Unit,
    /// A place that never comes back: after return, break, continue
    Never,
    Bool,
    Int,
    F32,
    F64,
    V2,
    V3,
    Str,
    List(Box<Type>),
    Opt(Box<Type>),
    Tuple(Vec<Type>),
    Shape(usize),
}

/// A shape: names and types of its fields.
#[derive(Clone, Debug)]
pub struct Shape {
    pub name: String,
    pub fields: Vec<(String, Type)>,
    /// Used when the field is not written. Kept as the tree that was read.
    pub defaults: Vec<Option<crate::syntax::Expr>>,
}

impl Shape {
    /// A shape that holds only the number of an outside thing: `value Head { outside: int, }`
    pub fn opaque(&self) -> bool {
        self.fields.len() == 1 && self.fields[0].0 == "outside" && self.fields[0].1 == Type::Int
    }
}

pub type Id = usize;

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
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub pos: Pos,
    pub params: Vec<(Id, bool)>,
    pub ret: Type,
    /// Keeps its answers in the store even when called inside a loop
    pub kept: bool,
    pub locals: Vec<Local>,
    pub body: Option<E>,
}

impl Type {
    /// Types that can be spread over registers
    pub fn flat(&self) -> bool {
        match self {
            Type::List(_) | Type::Shape(_) => false,
            Type::Opt(t) => t.flat(),
            Type::Tuple(v) => v.iter().all(Type::flat),
            _ => true,
        }
    }
    /// Types with no list inside, for which copying the bytes is enough
    pub fn plain(&self, shapes: &[Shape]) -> bool {
        match self {
            Type::List(_) => false,
            Type::Shape(i) => shapes[*i].fields.iter().all(|f| f.1.plain(shapes)),
            Type::Opt(t) => t.plain(shapes),
            Type::Tuple(v) => v.iter().all(|t| t.plain(shapes)),
            _ => true,
        }
    }
    /// Whether there is an outside thing inside. `deep` is a depth that makes shapes holding themselves end
    pub fn outside(&self, shapes: &[Shape], deep: usize) -> bool {
        match self {
            Type::List(t) | Type::Opt(t) => t.outside(shapes, deep),
            Type::Tuple(v) => v.iter().any(|t| t.outside(shapes, deep)),
            Type::Shape(i) => shapes[*i].opaque() || deep < 16 && shapes[*i].fields.iter().any(|f| f.1.outside(shapes, deep + 1)),
            _ => false,
        }
    }
    pub fn say(&self, shapes: &[Shape]) -> String {
        match self {
            Type::Unit | Type::Never => "nothing".into(),
            Type::Bool => "bool".into(),
            Type::Int => "int".into(),
            Type::F32 => "f32".into(),
            Type::F64 => "f64".into(),
            Type::V2 => "v2".into(),
            Type::V3 => "v3".into(),
            Type::Str => "str".into(),
            Type::List(t) => format!("[{}]", t.say(shapes)),
            Type::Opt(t) => format!("{}?", t.say(shapes)),
            Type::Tuple(v) => format!("({})", v.iter().map(|t| t.say(shapes)).collect::<Vec<_>>().join(", ")),
            Type::Shape(i) => shapes[*i].name.clone(),
        }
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
            K::Local(_) => true,
            // a value without parameters is computed once and everyone reads the same place
            K::Call(_, v) => v.is_empty() && e_reads(&self.ty),
            K::Field(e, _) | K::Comp(e, _) | K::At(e, ..) | K::CompAt(e, ..) | K::Unwrap(e, _) => e.place(),
            _ => false,
        }
    }
    pub fn root(&self) -> Option<Id> {
        match &self.k {
            K::Local(i) => Some(*i),
            K::Field(e, _) | K::Comp(e, _) | K::At(e, ..) | K::CompAt(e, ..) | K::Unwrap(e, _) => e.root(),
            _ => None,
        }
    }
}

fn e_reads(t: &Type) -> bool {
    !matches!(t, Type::Unit | Type::Never)
}
