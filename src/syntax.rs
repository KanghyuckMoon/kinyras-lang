//! Reads text into a tree. There are only nine top-level words: value, act, trait, impl, way, ask, fact, step, check.
use crate::Fail;

/// A place in the text: file number and byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Pos {
    pub file: u16,
    pub at: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Name(String),
    List(Box<Ty>),
    Opt(Box<Ty>),
    Tuple(Vec<Ty>),
    /// `[T; n]`
    Array(Box<Ty>, i64),
    /// `map<K, V>`, or `set<K>`
    Map(Box<Ty>, Option<Box<Ty>>),
    /// `&T`: looks at something that lies elsewhere
    Ref(Box<Ty>),
    /// `Arc<T>`
    Arc(Box<Ty>),
}

impl std::fmt::Display for Ty {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Ty::Name(n) => f.write_str(if n == "String" { "str" } else { n }),
            Ty::List(t) => write!(f, "[{t}]"),
            Ty::Opt(t) => write!(f, "{t}?"),
            Ty::Tuple(v) => write!(f, "({})", v.iter().map(Ty::to_string).collect::<Vec<_>>().join(", ")),
            Ty::Array(t, n) => write!(f, "[{t}; {n}]"),
            Ty::Map(k, Some(v)) => write!(f, "map<{k}, {v}>"),
            Ty::Map(k, None) => write!(f, "set<{k}>"),
            Ty::Ref(t) if matches!(**t, Ty::Opt(_)) => write!(f, "&({t})"),
            Ty::Ref(t) => write!(f, "&{t}"),
            Ty::Arc(t) => write!(f, "Arc<{t}>"),
        }
    }
}

/// `x: T` or `x: &mut T`.
#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: Ty,
    pub inout: bool,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub pos: Pos,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

/// A gathering loop: turns what the loop yields into one value. `continue` skips an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gather {
    List,
    Any,
    All,
    Sum,
    Min,
    Max,
    Count,
    First,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Int(i64),
    /// The same text read as f32 and as f64
    Float(f32, f64),
    Bool(bool),
    Str(String),
    Name(String),
    None,
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    /// `a ?? b`
    OrElse(Box<Expr>, Box<Expr>),
    /// A call by name. `x.f(a)` is the same as `f(x, a)`. The third field says whether it was written `x.f(a)`.
    Call(String, Vec<Expr>, bool),
    Dot(Box<Expr>, String),
    At(Box<Expr>, Box<Expr>),
    Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    Tuple(Vec<Expr>),
    /// `[a, b, c]`: whether two or three numbers are a v2, a v3 or a list is decided by the type expected there.
    List(Vec<Expr>),
    /// `[x; n]`
    Fill(Box<Expr>, Box<Expr>),
    Gather(Gather, Box<Loop>),
    Shape(String, Vec<(String, Expr)>, Option<Box<Expr>>),
    If(Box<Cond>, Block, Option<Block>),
    Match(Box<Expr>, Vec<Arm>),
    /// `matches!(e, pattern)`
    Is(Box<Expr>, Box<Pat>),
    /// `Colour::Red`, `Colour::Mix { a, b }`, `Colour::Grey(0.5)`: one alternative of a choice
    Pick(String, String, Fill),
    /// What the fields of the other alternatives of a choice hold. Never written in the text
    Zero,
    Block(Block),
    Mut(Box<Expr>),
    /// `&x`, where it could be told from `x`: an argument and a side of an operator never keep it
    Ref(Box<Expr>),
    Lambda(Vec<String>, Box<Expr>),
    As(Box<Expr>, Ty),
    /// `e?`: the answer, or leaves the value with the reason why there is none
    Try(Box<Expr>),
    /// `format!("..", a, name = b)`
    Format(String, Vec<(Option<String>, Expr)>),
}

#[derive(Clone, Debug)]
pub enum Cond {
    Yes(Expr),
    /// `if let pattern = e`
    Let(Pat, Expr),
}

/// `pattern if guard => body`
#[derive(Clone, Debug)]
pub struct Arm {
    pub pos: Pos,
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Block,
}

/// What follows the name of an alternative
#[derive(Clone, Debug)]
pub enum Fill {
    None,
    Tuple(Vec<Expr>),
    Named(Vec<(String, Expr)>),
}

#[derive(Clone, Debug)]
pub enum Pat {
    /// Gives a name. `_` gives none
    Name(String),
    Tuple(Vec<Pat>),
    // the rest only where something may not match: match, matches!, if let, while let, let .. else
    Some(Box<Pat>),
    None,
    /// A number, a string, true, false or the name of a value without parameters
    Is(Expr),
    /// from, to, whether `to` is included
    Range(Option<Expr>, Option<Expr>, bool),
    /// The choice, the alternative, its fields. The last says whether `..` stands for the fields not named
    Pick(Pos, String, String, Vec<(String, Pat)>, bool),
    Or(Vec<Pat>),
}

#[derive(Clone, Debug)]
pub struct Loop {
    /// `for par`: the items may be computed at the same time
    pub par: bool,
    /// `for unroll`: a shader writes the rounds out one after another
    pub unroll: bool,
    pub pat: Pat,
    pub inout: bool,
    pub over: Over,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub enum Over {
    Range(Expr, Expr, bool),
    List(Expr),
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub last: Option<Box<Expr>>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub pos: Pos,
    pub kind: Do,
}

#[derive(Clone, Debug)]
pub enum Do {
    Let(Pat, bool, Option<Ty>, Expr),
    /// `let pattern = e else { .. };`
    LetElse(Pat, Expr, Block),
    Set(Expr, Option<Op>, Expr),
    For(Loop),
    While(Cond, Block),
    Break,
    Continue,
    Return(Option<Expr>),
    Must(Expr, Option<String>),
    Expr(Expr),
}

/// How a shape or a choice is written in a file: what follows `as data`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InFile {
    /// Names in the file that are not in the source are passed over
    pub open: bool,
    /// How names are written when nothing else is said: `names "snake_case"`
    pub names: Option<String>,
    /// The field that says which alternative it is, beside the others: `tag "kind"`
    pub tag: Option<String>,
    /// `field as "name"`, `Alternative as "name"`, and `Alternative.field`
    pub keys: Vec<(String, String)>,
    /// Fields not written while they are at their default
    pub omit: Vec<String>,
}

/// One declaration. `text` is the original source, used for keys.
#[derive(Clone, Debug)]
pub struct Decl {
    pub pos: Pos,
    pub name: String,
    pub what: What,
    /// `as data`, only for shapes and choices
    pub data: Option<InFile>,
    /// `as rust "path"`: exported Rust uses this type of another crate instead of defining one
    pub rust: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Value {
    /// `act`: it uses files, the clock or something else outside the program. It may give another answer every time
    pub act: bool,
    pub params: Vec<Param>,
    pub ret: Option<Ty>,
    pub life: String,
    pub kept: bool,
    /// `kept 1024`: exported Rust remembers this many answers
    pub places: Option<i64>,
    pub reads: Vec<(String, Pos)>,
    pub truth: Option<Block>,
    /// None = to the bit
    pub same: Option<Expr>,
    pub same_said: bool,
}

#[derive(Clone, Debug)]
pub struct Way {
    pub value: String,
    pub trial: bool,
    pub outside: bool,
    /// `using tactic`
    pub using: Option<(String, Pos)>,
    pub body: Option<Block>,
}

#[derive(Clone, Debug)]
pub enum What {
    Shape(Vec<(Param, Option<Expr>)>),
    /// The alternatives: name, whether the fields are written `(..)`, fields
    Choice(Vec<(String, bool, Vec<(String, Ty)>)>),
    Value(Value),
    Way(Way),
    /// condition, number, unit
    Ask(Vec<(String, Option<Expr>)>),
    Fact(Vec<(String, Option<Expr>)>),
    Step(Vec<String>, Vec<String>, Block),
    Check(Block),
    /// Methods, and the path of the Rust trait that it stands for (`crate::traits`)
    Trait(Vec<Method>, Option<String>),
    /// `impl Trait for Shape` (the name is that of the shape), or without a trait. The methods are values named `Shape::method`
    Impl(Option<(String, Pos)>, Vec<Decl>),
}

/// A method of a trait, not read yet: what `Self` is differs for every shape that has it
#[derive(Clone, Debug)]
pub struct Method {
    pub name: String,
    pub pos: Pos,
    /// It is written out, so a shape need not write its own
    pub body: bool,
    toks: Vec<(T, u32)>,
}

impl Method {
    /// The method of the shape or trait `me`, the types `T!` in it, and the integers of Rust that `int` stands for: the name of the
    /// parameter, or `->` for the answer
    pub fn read(&self, me: &str) -> R<(Decl, Vec<Decl>, Vec<(String, String)>)> {
        let mut p = Parser::new(self.toks.clone(), self.pos.file);
        p.me = Some(me.into());
        rename(&mut p.toks, me);
        let mut d = p.decl()?;
        d.name = format!("{me}::{}", d.name);
        Ok((d, p.tries.into_iter().map(|(t, e)| tried(self.pos, t, e)).collect(), p.wide))
    }
}
/// `Self` is `me`
fn rename(toks: &mut [(T, u32)], me: &str) {
    for t in toks {
        if matches!(&t.0, T::Id(x) if x == "Self") {
            t.0 = T::Id(me.into());
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum T {
    Id(String),
    Int(i64),
    /// The same text read as f32 and as f64
    Float(f32, f64),
    Str(String),
    Sym(&'static str),
    End,
}

const SYM: &[&str] = &[
    "..=", "->", "=>", "|>", "<=", ">=", "==", "!=", "&&", "||", "??", "..", "+=", "-=", "*=", "/=", "(", ")", "{", "}", "[", "]", ",", ";", ":", ".", "+", "-", "*", "/", "%", "<", ">", "=", "!", "&",
    "|", "?",
];
const NAMES: [&str; 8] = ["lowercase", "UPPERCASE", "PascalCase", "camelCase", "snake_case", "SCREAMING_SNAKE_CASE", "kebab-case", "SCREAMING-KEBAB-CASE"];
/// The name of the parameter of an act that takes nothing
pub const UNSEEN: &str = ".";
const WORDS: [&str; 9] = ["value", "act", "trait", "impl", "way", "ask", "fact", "step", "check"];

type R<X> = Result<X, Fail>;

pub struct Parser {
    toks: Vec<(T, u32)>,
    i: usize,
    file: u16,
    /// Inside `if x {`, `name {` is not read as a shape.
    bare: bool,
    /// The types written as `T!` or `Result<T, E>`: the answer and the reason
    tries: Vec<(Ty, Ty)>,
    /// The shape whose methods are read, for `self`
    me: Option<String>,
    wide: Vec<(String, String)>,
}

/// The name of the choice that `T!` (when the reason is a string) and `Result<T, E>` stand for
pub fn tried_name(t: &str, e: &str) -> String {
    if e == "str" { format!("{t}!") } else { format!("Result<{t}, {e}>") }
}
/// Whether a choice with this name was made by `tried`
pub fn is_tried(name: &str) -> bool {
    name.ends_with('!') || name.starts_with("Result<")
}
/// `T!` as a choice: `Ok(T)` or `Err(E)`
pub fn tried(pos: Pos, t: Ty, e: Ty) -> Decl {
    let one = |n: &str, t| (n.to_string(), true, vec![("0".to_string(), t)]);
    Decl { pos, name: tried_name(&t.to_string(), &e.to_string()), what: What::Choice(vec![one("Ok", t), one("Err", e)]), data: None, rust: None }
}

pub fn read(file: u16, src: &str) -> R<Vec<Decl>> {
    let mut p = Parser::new(lex(file, src)?, file);
    let mut out = Vec::new();
    while p.toks[p.i].0 != T::End {
        out.push(p.decl()?);
    }
    out.extend(p.tries.drain(..).map(|(t, e)| tried(Pos { file, at: 0 }, t, e)));
    Ok(out)
}

fn lex(file: u16, s: &str) -> R<Vec<(T, u32)>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < b.len() {
        let at = i;
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if s[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if let (b'\'' | b'b', Some((text, end))) = (c, character(s, if c == b'b' { at + 1 } else { at })) {
            // 'a' is a string of one character, b'a' its number
            out.push((if c == b'b' { T::Int(text as i64) } else { T::Str(text.into()) }, at as u32));
            i = end;
        } else if let Some((text, end)) = raw(s, at) {
            out.push((T::Str(text), at as u32));
            i = end;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && word(b[i]) {
                i += 1;
            }
            out.push((T::Id(s[at..i].into()), at as u32));
        } else if c.is_ascii_digit() {
            let mut real = false;
            let hex = b[i] == b'0' && b.get(i + 1) == Some(&b'x');
            if hex {
                i += 2;
                while i < b.len() && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                    i += 1;
                }
            }
            while !hex && i < b.len() {
                if b[i].is_ascii_digit() || b[i] == b'_' {
                    i += 1;
                } else if b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit) && !real {
                    real = true;
                    i += 1;
                } else if b[i] == b'e' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == b'-') {
                    real = true;
                    i += 2;
                } else {
                    break;
                }
            }
            let text = s[at..i].replace('_', "");
            // suffixes such as 1.0f32, 170f32, 1u32 are read and dropped
            for tail in ["f32", "i64", "usize", "u32", "i32", "u16", "u8"] {
                if s[i..].starts_with(tail) {
                    if tail.len() < 4 && !["f32", "i64"].contains(&tail) {
                        return Err(Fail::new(Pos { file, at: at as u32 }, "K001", format!("a number does not end in {tail}"), "a number has the type that is wanted where it stands", format!("write {tail}({text})")));
                    }
                    real |= tail == "f32";
                    i += tail.len();
                    break;
                }
            }
            out.push((if real { T::Float(text.parse().unwrap(), text.parse().unwrap()) } else { T::Int(text.strip_prefix("0x").map_or_else(|| text.parse(), |h| i64::from_str_radix(h, 16)).map_err(|_| Fail::new(Pos { file, at: at as u32 }, "K001", "number too large", "integers have at most 64 bits", "use a smaller number"))?) }, at as u32));
        } else if c == b'"' {
            let (text, end) = quoted(s, at).map_err(|(at, what, fix)| Fail::new(Pos { file, at: at as u32 }, "K001", what, "strings are written as in Rust", fix))?;
            out.push((T::Str(text), at as u32));
            i = end;
        } else if let Some(x) = SYM.iter().find(|x| s[i..].starts_with(**x)) {
            out.push((T::Sym(x), at as u32));
            i += x.len();
        } else {
            let (why, fix) = if c == b'\'' { ("one character is written 'a', and a string in double quotes", "write \"..\"") } else { ("names use only ASCII letters, digits and `_`", "remove this character") };
            return Err(Fail::new(Pos { file, at: at as u32 }, "K001", "unreadable character", why, fix));
        }
    }
    out.push((T::End, s.len().saturating_sub(1) as u32));
    Ok(out)
}

/// The character between `'` and `'`, and where the text goes on after it
fn character(s: &str, at: usize) -> Option<(char, usize)> {
    let inside = s[at..].strip_prefix('\'')?;
    let end = if let Some(e) = inside.strip_prefix('\\') { 1 + e.char_indices().skip(1).find(|x| x.1 == '\'')?.0 } else { inside.chars().next()?.len_utf8() };
    if !inside[end..].starts_with('\'') {
        return None;
    }
    let text = if &inside[..end] == "\"" { "\"".into() } else { quoted(&format!("\"{}\"", &inside[..end]), 0).ok()?.0 };
    let mut c = text.chars();
    Some((c.next().filter(|_| c.next().is_none())?, at + 2 + end))
}
/// `r"a\b"` and `r#"a"b"#`, and where the text goes on after it
fn raw(s: &str, at: usize) -> Option<(String, usize)> {
    let rest = s[at..].strip_prefix('r')?;
    let marks = rest.len() - rest.trim_start_matches('#').len();
    let inside = rest[marks..].strip_prefix('"')?;
    let end = inside.find(&format!("\"{}", "#".repeat(marks)))?;
    Some((inside[..end].into(), at + 1 + marks + 1 + end + 1 + marks))
}
/// The string that opens at `at`, and where the text goes on after it
fn quoted(s: &str, at: usize) -> std::result::Result<(String, usize), (usize, &'static str, &'static str)> {
    let mut out = String::new();
    let mut chars = s[at + 1..].char_indices().map(|(i, c)| (at + 1 + i, c));
    while let Some((i, c)) = chars.next() {
        out.push(match c {
            '"' => return Ok((out, i + 1)),
            '\\' => match chars.next().map(|x| x.1) {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('0') => '\0',
                Some(c @ ('\\' | '"' | '\'')) => c,
                Some('u') => {
                    let hex: String = chars.by_ref().map(|x| x.1).take_while(|c| *c != '}' && *c != '"').collect();
                    let c = hex.strip_prefix('{').and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
                    c.ok_or((i, "not a character", "write \\u{e9} with the number of a character, or the character itself"))?
                }
                _ => return Err((i, "unknown escape in a string", "use \\n \\t \\r \\0 \\\\ \\\" or \\u{e9}; write \\\\ for a backslash")),
            },
            c => c,
        });
    }
    Err((at, "this string does not end", "close it with \""))
}

impl Parser {
    fn new(toks: Vec<(T, u32)>, file: u16) -> Parser {
        Parser { toks, i: 0, file, bare: false, tries: Vec::new(), me: None, wide: Vec::new() }
    }
    /// The integers of Rust that `int` stands for
    fn widely(&mut self, name: &str) {
        if let T::Id(x) = self.t() {
            if ["usize", "u64"].contains(&x.as_str()) {
                self.wide.push((name.into(), x.clone()));
            }
        }
    }
    /// `self`, `&self`, `&mut self`
    fn own(&mut self) -> R<Option<Param>> {
        let Some(me) = self.me.clone() else { return Ok(None) };
        let from = self.i;
        let and = self.sym("&");
        let inout = self.kw("mut");
        if !self.kw("self") || self.is(":") {
            self.i = from;
            return Ok(None);
        }
        if inout && !and {
            self.i = from;
            return self.fail("K002", "`mut self` cannot be used", "a value given to a method never changes for its caller", "&mut self changes the caller's; to change a copy: var x = self;");
        }
        Ok(Some(Param { name: "self".into(), ty: Ty::Name(me), inout }))
    }
    /// Where the bracket that is open here closes
    fn closes(&self) -> usize {
        let mut deep = 0;
        for (k, t) in self.toks.iter().enumerate().skip(self.i) {
            match t.0 {
                T::Sym("(" | "{" | "[") => deep += 1,
                T::Sym(")" | "}" | "]") => deep -= 1,
                _ => {}
            }
            if deep == 0 {
                return k;
            }
        }
        self.toks.len() - 1
    }
    /// `{ value name(self) -> type; value other(self) -> type { .. } }`
    fn methods(&mut self) -> R<Vec<Method>> {
        self.need("{", "to open the trait")?;
        let mut v = Vec::new();
        while !self.sym("}") {
            let (from, pos) = (self.i, self.pos());
            if !self.is_kw("value") && !self.is_kw("act") {
                return self.fail("K002", "expected `value` or `act`", "a trait lists what its shapes can do", "value name(self, x: type) -> type;");
            }
            self.i += 1;
            let name = self.id("a method")?;
            while !self.is(";") && !self.is("{") {
                if *self.t() == T::End || self.is("}") {
                    self.need(";", "at the end of the method")?;
                }
                self.i = self.closes() + 1;
            }
            let body = self.is("{");
            self.i = if body { self.closes() + 1 } else { self.i + 1 };
            let mut toks = self.toks[from..self.i.min(self.toks.len())].to_vec();
            if !body {
                let at = toks.pop().unwrap().1;
                toks.extend([(T::Sym("{"), at), (T::Sym("}"), at)]);
            }
            toks.push((T::End, toks.last().unwrap().1));
            v.push(Method { name, pos, body, toks });
        }
        Ok(v)
    }
    fn t(&self) -> &T {
        &self.toks[self.i].0
    }
    fn ahead(&self, n: usize) -> &T {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].0
    }
    fn pos(&self) -> Pos {
        Pos { file: self.file, at: self.toks[self.i].1 }
    }
    fn is(&self, s: &str) -> bool {
        matches!(self.t(), T::Sym(x) if *x == s)
    }
    fn is_kw(&self, s: &str) -> bool {
        matches!(self.t(), T::Id(x) if x == s)
    }
    fn sym(&mut self, s: &str) -> bool {
        let y = self.is(s);
        self.i += usize::from(y);
        y
    }
    fn kw(&mut self, s: &str) -> bool {
        let y = self.is_kw(s);
        self.i += usize::from(y);
        y
    }
    fn prev(&self) -> String {
        match &self.toks[self.i.max(1) - 1].0 {
            T::Id(x) | T::Str(x) => x.clone(),
            T::Int(x) => x.to_string(),
            T::Float(x, _) => x.to_string(),
            T::Sym(x) => (*x).into(),
            T::End => String::new(),
        }
    }
    fn fail<X>(&self, code: &'static str, what: impl Into<String>, why: impl Into<String>, fix: impl Into<String>) -> R<X> {
        Err(Fail::new(self.pos(), code, what, why, fix))
    }
    fn need(&mut self, s: &str, place: &str) -> R<()> {
        if self.sym(s) {
            return Ok(());
        }
        let prev = self.prev();
        self.fail("K002", format!("expected `{s}` {place}"), format!("what starts before `{prev}` is not finished"), format!("put `{s}` before this place"))
    }
    fn id(&mut self, place: &str) -> R<String> {
        if let T::Id(x) = self.t().clone() {
            self.i += 1;
            return Ok(x);
        }
        self.fail("K002", format!("expected a name for {place}"), "names start with an ASCII letter", "write a name")
    }
    fn names(&mut self) -> R<Vec<(String, Pos)>> {
        let mut v = Vec::new();
        loop {
            let p = self.pos();
            v.push((self.id("what is read")?, p));
            if !self.sym(",") {
                return Ok(v);
            }
        }
    }
    fn ty(&mut self) -> R<Ty> {
        let borrows = self.sym("&");
        let mut t = if self.sym("[") {
            let t = self.ty()?;
            // [f32; 3] is v3, [f32; 2] is v2
            if self.sym(";") {
                let n = self.t().clone();
                self.i += 1;
                self.need("]", "at the end of the type")?;
                match (&t, n) {
                    (Ty::Name(x), T::Int(2)) if x == "f32" => Ty::Name("v2".into()),
                    (Ty::Name(x), T::Int(3)) if x == "f32" => Ty::Name("v3".into()),
                    (_, T::Int(n @ 1..=65536)) => Ty::Array(Box::new(t), n),
                    _ => return self.fail("K002", "the length of an array must be a number from 1 to 65536", "the length is a part of the type", "write [T; 4], or [T] for a list of any length"),
                }
            } else {
                self.need("]", "at the end of the list type")?;
                Ty::List(Box::new(t))
            }
        } else if self.sym("(") {
            let mut v = Vec::new();
            let mut one = false;
            while !self.sym(")") {
                v.push(self.ty()?);
                if !self.sym(",") {
                    self.need(")", "at the end of the tuple type")?;
                    one = v.len() == 1;
                    break;
                }
            }
            if one { v.remove(0) } else { Ty::Tuple(v) }
        } else {
            // `&impl Trait` and `&dyn Trait`: what a trait stands for is always known
            if (self.is_kw("impl") || self.is_kw("dyn")) && matches!(self.ahead(1), T::Id(_)) {
                self.i += 1;
            }
            let n = self.id("a type")?;
            match n.as_str() {
                "Box" if self.is("<") && matches!(self.ahead(1), T::Id(x) if x == "dyn") => {
                    self.i += 1;
                    let t = self.ty()?;
                    self.need(">", "at the end of the type")?;
                    t
                }
                "V" | "point" | "dir" => Ty::Name("v3".into()),
                "usize" | "i64" | "u64" => Ty::Name("int".into()),
                "Arc" if self.sym("<") => {
                    let t = self.ty()?;
                    self.need(">", "at the end of the type")?;
                    Ty::Arc(Box::new(t))
                }
                "Option" | "Vec" if self.sym("<") => {
                    let t = self.ty()?;
                    self.need(">", "at the end of the type")?;
                    if n == "Vec" { Ty::List(Box::new(t)) } else { Ty::Opt(Box::new(t)) }
                }
                "Result" if self.sym("<") => {
                    let t = self.ty()?;
                    let e = if self.sym(",") { self.ty()? } else { Ty::Name("str".into()) };
                    self.need(">", "at the end of the type")?;
                    self.tried(t, e)
                }
                "map" | "BTreeMap" | "HashMap" if self.sym("<") => {
                    let k = self.ty()?;
                    self.need(",", "between the key and the value")?;
                    let v = self.ty()?;
                    self.need(">", "at the end of the type")?;
                    Ty::Map(Box::new(k), Some(Box::new(v)))
                }
                "set" | "BTreeSet" | "HashSet" if self.sym("<") => {
                    let k = self.ty()?;
                    self.need(">", "at the end of the type")?;
                    Ty::Map(Box::new(k), None)
                }
                _ => Ty::Name(n),
            }
        };
        // `&T?` is `(&T)?`, as `Option<&T>` in Rust. A number is as cheap as the way to it
        if borrows && !matches!(&t, Ty::Ref(_)) && !matches!(&t, Ty::Name(n) if ["bool", "int", "u8", "u16", "u32", "i32", "f32", "f64", "v2", "v3"].contains(&n.as_str())) {
            t = Ty::Ref(Box::new(t));
        }
        loop {
            if self.sym("?") {
                t = Ty::Opt(Box::new(t));
            } else if self.sym("!") {
                t = self.tried(t, Ty::Name("str".into()));
            } else {
                return Ok(t);
            }
        }
    }
    /// `T!`: the answer or why there is none. It is a choice like any other
    fn tried(&mut self, t: Ty, e: Ty) -> Ty {
        let n = tried_name(&t.to_string(), &e.to_string());
        if !self.tries.iter().any(|x| tried_name(&x.0.to_string(), &x.1.to_string()) == n) {
            self.tries.push((t, e));
        }
        Ty::Name(n)
    }
    fn text(&mut self, place: &str) -> R<String> {
        if let T::Str(x) = self.t().clone() {
            self.i += 1;
            return Ok(x);
        }
        self.fail("K002", format!("expected a name in quotes {place}"), "it is how a file writes it", "write it in quotes: \"name\"")
    }
    /// `as data open names "snake_case" tag "kind"`, `as rust "path::Name"`, or both
    fn data(&mut self) -> R<(Option<InFile>, Option<String>)> {
        if !self.kw("as") {
            return Ok((None, None));
        }
        let (mut d, mut rust) = (None::<InFile>, None);
        loop {
            if self.kw("data") {
                d = Some(InFile::default());
            } else if self.kw("rust") {
                let path = self.text("after `rust`")?;
                let name = |x: &str| x.starts_with(|c: char| c.is_alphabetic() || c == '_') && x.chars().all(|c| c.is_alphanumeric() || c == '_');
                if !path.contains("::") || !path.split("::").all(name) {
                    self.i -= 1;
                    return self.fail("K002", format!("`{path}` is not the path of a Rust type"), "exported Rust writes `use` in front of it", "rust \"crate_name::module::Name\"");
                }
                rust = Some(path);
            } else if let Some(d) = &mut d {
                if self.kw("open") {
                    d.open = true;
                } else if self.kw("names") {
                    let n = self.text("after `names`")?;
                    if !NAMES.contains(&n.as_str()) {
                        self.i -= 1;
                        return self.fail("K002", format!("`{n}` is not a way to write names"), format!("the ways are: {}", NAMES.join(", ")), near(&n, &NAMES.map(String::from)).map_or("use one of these, or write one name with `as \"name\"`".into(), |y| format!("did you mean \"{y}\"?")));
                    }
                    d.names = Some(n);
                } else if self.kw("tag") {
                    d.tag = Some(self.text("after `tag`")?);
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if d.is_none() && rust.is_none() {
            return self.fail("K002", "expected `data` or `rust` after `as`", "a shape that files hold is written `value Name as data { .. }`, one that a Rust crate defines `value Name as rust \"path::Name\" { .. }`", "write data");
        }
        Ok((d, rust))
    }
    /// `as "name"` after the name of a field or an alternative
    fn key(&mut self, name: &str, data: &mut Option<InFile>) -> R<()> {
        if !self.is_kw("as") {
            return Ok(());
        }
        let Some(d) = data else {
            return self.fail("K002", format!("`{name}` has a name for files, but its shape is not for files"), "only a shape written `as data` is read and written", "value Name as data { .. }");
        };
        self.i += 1;
        d.keys.push((name.into(), self.text("after `as`")?));
        Ok(())
    }
    fn params(&mut self, end: &str, data: &mut Option<InFile>) -> R<Vec<(Param, Option<Expr>)>> {
        let mut v = Vec::new();
        if let Some(p) = self.own()? {
            v.push((p, None));
            if !self.sym(",") && !self.is(end) {
                self.need(end, "at the end of the parameters")?;
            }
        }
        while !self.sym(end) {
            let mut inout = self.kw("mut");
            let name = self.id("a parameter")?;
            self.key(&name, data)?;
            self.need(":", "after the name")?;
            if self.is("&") && matches!(self.ahead(1), T::Id(x) if x == "mut") {
                self.i += 2;
                inout = true;
            }
            self.widely(&name);
            let ty = self.ty()?;
            let default = if self.sym("=") { Some(self.expr()?) } else { None };
            if self.is_kw("omit") {
                if default.is_none() && !matches!(ty, Ty::Opt(_)) {
                    return self.fail("K002", format!("`{name}` has no default"), "`omit` leaves a field out of the file while it is at its default", format!("{name}: type = default omit"));
                }
                let Some(d) = data else {
                    return self.fail("K002", "`omit` is used in a shape that is not for files", "only a shape written `as data` is read and written", "value Name as data { .. }");
                };
                self.i += 1;
                d.omit.push(name.clone());
            }
            v.push((Param { name, ty, inout }, default));
            if !self.sym(",") && !self.sym(";") {
                self.need(end, "at the end of the parameters")?;
                break;
            }
        }
        Ok(v)
    }
    fn decl(&mut self) -> R<Decl> {
        let pos = self.pos();
        let word = self.id("a declaration")?;
        match word.as_str() {
            "value" | "act" => {
                let act = word == "act";
                let name = self.id("a value")?;
                let (mut data, rust) = if act { (None, None) } else { self.data()? };
                if act && !self.is("(") {
                    return self.fail("K002", format!("expected `(` after `act {name}`"), "an act is done every time it is called, also when it takes nothing", format!("act {name}() -> type {{ .. }}"));
                }
                if self.is("{") && matches!(self.ahead(1), T::Id(x) if x.starts_with(|c: char| c.is_ascii_uppercase())) && !matches!(self.ahead(2), T::Sym(":")) {
                    return Ok(Decl { pos, name, what: What::Choice(self.choice(&mut data)?), data, rust });
                }
                if self.sym("{") {
                    let fields = self.params("}", &mut data)?;
                    if data.as_ref().is_some_and(|d| d.tag.is_some()) {
                        return Err(Fail::new(pos, "K002", format!("`{name}` has a tag, but no alternatives"), "a tag says which alternative of a choice it is", "remove the tag"));
                    }
                    return Ok(Decl { pos, name, what: What::Shape(fields), data, rust });
                }
                if data.is_some() || rust.is_some() {
                    return self.fail("K002", "expected `{` after `as`", "only shapes and choices are read and written", "value Name as data { field: type, }");
                }
                let mut params: Vec<Param> = if self.sym("(") { self.params(")", &mut None)?.into_iter().map(|p| Param { ty: if let Ty::Ref(t) = p.0.ty { *t } else { p.0.ty }, ..p.0 }).collect() } else { Vec::new() };
                if act && params.is_empty() {
                    // what takes nothing is computed once and kept, so an act that takes nothing is given a number that nobody sees
                    params.push(Param { name: UNSEEN.into(), ty: Ty::Name("int".into()), inout: false });
                }
                let ret = if self.sym("->") { self.widely("->"); Some(self.ty()?) } else { None };
                // unless told otherwise, a value is stored and must match to the bit
                let life = ["store", "tick", "frame"].into_iter().find(|x| self.kw(x)).unwrap_or("store").to_string();
                let mut kept = self.kw("kept");
                let mut places = None;
                if let (true, T::Int(n)) = (kept, self.t().clone()) {
                    places = Some(n);
                    kept = false;
                    self.i += 1;
                }
                let open = self.i;
                self.need("{", "to open the body of the value")?;
                let mut v = Value { act, params, ret, life, kept, places, reads: Vec::new(), truth: None, same: None, same_said: false };
                if self.me.is_some() && self.is("}") || !self.is("}") && !["reads", "truth", "same"].iter().any(|x| self.is_kw(x)) {
                    // when there is only one way to compute it, the body is written directly. That of a method may be empty
                    self.i = open;
                    v.truth = Some(self.block()?);
                    v.same_said = true;
                    return Ok(Decl { pos, name, what: What::Value(v), data: None, rust: None });
                }
                while !self.sym("}") {
                    let p = self.pos();
                    match self.id("a line of the value")?.as_str() {
                        "reads" => v.reads = self.names()?,
                        "truth" => {
                            if self.is("{") {
                                v.truth = Some(self.block()?);
                                self.sym(";");
                                continue;
                            }
                            let e = self.expr()?;
                            v.truth = Some(Block { stmts: Vec::new(), last: Some(Box::new(e)) });
                        }
                        "same" => {
                            v.same_said = true;
                            if !self.kw("bits") {
                                v.same = Some(self.expr()?);
                            }
                        }
                        x => return Err(Fail::new(p, "K003", format!("`{x}` cannot be used inside a value"), "a value holds only reads, truth and same", "write the computation inside `truth { .. }`")),
                    }
                    self.need(";", "at the end of the line")?;
                }
                if !v.same_said && v.life != "store" {
                    return Err(Fail::new(pos, "K013", format!("`{name}` has no `same`"), "without knowing what counts as the same answer, nothing can be skipped or compared", "write same bits; or same 0.02;"));
                }
                Ok(Decl { pos, name, what: What::Value(v), data: None, rust: None })
            }
            "trait" => {
                let name = self.id("a trait")?;
                let rust = self.data()?.1;
                Ok(Decl { pos, name, what: What::Trait(self.methods()?, rust), data: None, rust: None })
            }
            "impl" => {
                let mut at = self.pos();
                let mut name = self.id("a shape")?;
                let mut of = None;
                if self.kw("for") {
                    of = Some((name, at));
                    at = self.pos();
                    name = self.id("a shape")?;
                }
                if !self.is("{") {
                    self.need("{", "to open the methods")?;
                }
                let to = self.closes();
                let from = self.i;
                rename(&mut self.toks[from..to], &name);
                self.i += 1;
                self.me = Some(name.clone());
                let mut v = Vec::new();
                while !self.sym("}") {
                    if !self.is_kw("value") && !self.is_kw("act") {
                        return self.fail("K002", "expected `value` or `act`", "only values and acts belong to a shape", "value name(self, x: type) -> type { .. }");
                    }
                    let mut d = self.decl()?;
                    if !matches!(d.what, What::Value(_)) {
                        return Err(Fail::new(d.pos, "K002", format!("the shape `{}` is written inside `{name}`", d.name), "only values and acts belong to a shape", "write it outside the impl"));
                    }
                    d.name = format!("{name}::{}", d.name);
                    v.push(d);
                }
                self.me = None;
                Ok(Decl { pos: at, name, what: What::Impl(of, v), data: None, rust: None })
            }
            "way" => {
                let value = self.id("a value")?;
                self.need(".", "before the name of the way")?;
                let name = self.id("a way")?;
                let mut w = Way {
                    value,
                    trial: false,
                    outside: false,
                    using: None,
                    body: None,
                };
                loop {
                    if self.kw("on") {
                        while self.kw("cpu") || self.kw("gpu") {}
                    } else if self.kw("trial") {
                        w.trial = true;
                    } else if self.kw("outside") {
                        w.outside = true;
                    } else if self.kw("using") {
                        let p = self.pos();
                        w.using = Some((self.id("a tactic")?, p));
                    } else {
                        break;
                    }
                }
                if self.is("{") {
                    w.body = Some(self.block()?);
                } else {
                    self.need(";", "at the end of a way without a body")?;
                }
                Ok(Decl { pos, name, what: What::Way(w), data: None, rust: None })
            }
            "ask" | "fact" => {
                let name = self.id("a value")?;
                self.need("{", "to open the body")?;
                let mut v = Vec::new();
                while !self.sym("}") {
                    let n = self.id("a condition")?;
                    let x = if self.is(";") { None } else { Some(self.expr()?) };
                    if let T::Id(_) = self.t() {
                        self.i += 1;
                    }
                    self.need(";", "at the end of the line")?;
                    v.push((n, x));
                }
                Ok(Decl { pos, name, what: if word == "ask" { What::Ask(v) } else { What::Fact(v) }, data: None, rust: None })
            }
            "step" => {
                let name = self.id("a step")?;
                if self.kw("save") {
                    self.i += 1;
                }
                let mut lists = [Vec::new(), Vec::new()];
                for (k, w) in ["reads", "writes"].into_iter().enumerate() {
                    if !self.kw(w) {
                        return self.fail("K011", format!("step has no `{w}`"), "the order can only be worked out from what is read and written", "step name reads a writes b { }");
                    }
                    lists[k] = self.names()?.into_iter().map(|x| x.0).collect();
                }
                let [r, w] = lists;
                Ok(Decl { pos, name, what: What::Step(r, w, self.block()?), data: None, rust: None })
            }
            "check" => {
                let name = self.id("a check")?;
                Ok(Decl { pos, name, what: What::Check(self.block()?), data: None, rust: None })
            }
            x => {
                let fix = match x {
                    "fn" | "func" | "def" | "function" | "pub" => "value name(params) -> type { .. }".into(),
                    "struct" | "class" | "type" => "value name { field: type, }".into(),
                    "interface" | "protocol" => "trait Name { value method(self) -> type; }".into(),
                    "enum" => "value Name { One, Two { field: type }, Three(type), }".into(),
                    "let" | "const" | "static" => "value name -> type { expr }".into(),
                    "test" | "assert" | "mod" => "check name { .. must condition; }".into(),
                    _ => near(x, &WORDS.map(String::from)).map_or("use one of them".into(), |y| format!("change it to `{y}`")),
                };
                Err(Fail::new(pos, "K004", format!("`{x}` does not start a declaration"), "the only top-level words are value, act, trait, impl, way, ask, fact, step, check", fix))
            }
        }
    }
    /// `{ One, Two { field: type }, Three(type), }`
    fn choice(&mut self, data: &mut Option<InFile>) -> R<Vec<(String, bool, Vec<(String, Ty)>)>> {
        self.need("{", "to open the choice")?;
        let mut v = Vec::new();
        while !self.sym("}") {
            let name = self.id("an alternative")?;
            if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
                self.i -= 1;
                return self.fail("K002", format!("the alternative `{name}` starts with a small letter"), "in a pattern a small name would stand for anything", "start it with a capital letter");
            }
            self.key(&name, data)?;
            let mut fields = Vec::new();
            let tuple = self.sym("(");
            if tuple {
                while !self.sym(")") {
                    fields.push((fields.len().to_string(), self.ty()?));
                    if !self.sym(",") {
                        self.need(")", "at the end of the alternative")?;
                        break;
                    }
                }
            } else if self.sym("{") {
                while !self.sym("}") {
                    let n = self.id("a field")?;
                    self.key(&format!("{name}.{n}"), data)?;
                    self.need(":", "after the name")?;
                    fields.push((n, self.ty()?));
                    if !self.sym(",") {
                        self.need("}", "at the end of the alternative")?;
                        break;
                    }
                }
            }
            v.push((name, tuple, fields));
            if !self.sym(",") {
                self.need("}", "at the end of the choice")?;
                break;
            }
        }
        Ok(v)
    }
    /// `match e { pattern if guard => body, .. }`
    fn arms(&mut self) -> R<Vec<Arm>> {
        self.need("{", "to open the arms")?;
        let bare = std::mem::replace(&mut self.bare, false);
        let mut v = Vec::new();
        while !self.sym("}") {
            let pos = self.pos();
            let pat = self.pattern()?;
            let guard = if self.kw("if") { Some(self.expr()?) } else { None };
            self.need("=>", "after the pattern")?;
            let at = self.pos();
            let braced = self.is("{");
            let one = |kind| Block { stmts: vec![Stmt { pos: at, kind }], last: None };
            let body = if braced {
                self.block()?
            } else if self.kw("return") {
                one(Do::Return(if self.is(",") || self.is("}") { None } else { Some(self.expr()?) }))
            } else if self.kw("break") {
                one(Do::Break)
            } else if self.kw("continue") {
                one(Do::Continue)
            } else {
                let e = self.expr()?;
                match self.set() {
                    Some(op) => one(Do::Set(e, op, self.expr()?)),
                    None => Block { stmts: Vec::new(), last: Some(Box::new(e)) },
                }
            };
            v.push(Arm { pos, pat, guard, body });
            if !self.sym(",") && !braced {
                self.need("}", "at the end of the arms")?;
                break;
            }
        }
        self.bare = bare;
        Ok(v)
    }
    /// `=`, `+=` and the like
    fn set(&mut self) -> Option<Option<Op>> {
        let (_, op) = [("=", None), ("+=", Some(Op::Add)), ("-=", Some(Op::Sub)), ("*=", Some(Op::Mul)), ("/=", Some(Op::Div))].into_iter().find(|(s, _)| self.is(s))?;
        self.i += 1;
        Some(op)
    }
    /// A pattern that may not match
    fn pattern(&mut self) -> R<Pat> {
        self.sym("|");
        let first = self.one_pattern()?;
        if !self.is("|") {
            return Ok(first);
        }
        let mut v = vec![first];
        while self.sym("|") {
            v.push(self.one_pattern()?);
        }
        Ok(Pat::Or(v))
    }
    fn patterns(&mut self, end: &str) -> R<Vec<Pat>> {
        let mut v = Vec::new();
        while !self.sym(end) {
            v.push(self.pattern()?);
            if !self.sym(",") {
                self.need(end, "at the end of the pattern")?;
                break;
            }
        }
        Ok(v)
    }
    fn one_pattern(&mut self) -> R<Pat> {
        self.sym("&");
        let pos = self.pos();
        if self.sym("(") {
            let mut v = self.patterns(")")?;
            return Ok(match v.len() { 0 => Pat::Name("_".into()), 1 => v.remove(0), _ => Pat::Tuple(v) });
        }
        if self.sym("[") {
            return Ok(Pat::Tuple(self.patterns("]")?));
        }
        if let T::Id(x) = self.t().clone() {
            let path = matches!(self.ahead(1), T::Sym(":")) && matches!(self.ahead(2), T::Sym(":"));
            match x.as_str() {
                "true" | "false" => {
                    self.i += 1;
                    return Ok(Pat::Is(Expr { pos, kind: Kind::Bool(x == "true") }));
                }
                "None" => {
                    self.i += 1;
                    return Ok(Pat::None);
                }
                "Some" => {
                    self.i += 1;
                    self.need("(", "after Some")?;
                    let p = self.pattern()?;
                    self.need(")", "at the end of Some")?;
                    return Ok(Pat::Some(Box::new(p)));
                }
                "Ok" | "Err" if !path => {
                    self.i += 1;
                    self.need("(", &format!("after {x}"))?;
                    let p = self.pattern()?;
                    self.need(")", &format!("at the end of {x}"))?;
                    return Ok(Pat::Pick(pos, String::new(), x, vec![("0".into(), p)], false));
                }
                "mut" | "ref" => return self.fail("K002", format!("`{x}` cannot be used in a pattern"), "names made by a pattern never change", "copy it inside: var y = x;"),
                _ if !path && !x.starts_with(|c: char| c.is_ascii_uppercase()) => {
                    self.i += 1;
                    return Ok(Pat::Name(x));
                }
                _ => {}
            }
        }
        // a name, a number, a string, or a range of numbers
        let end = |p: &Parser| p.is("..") || p.is("..=");
        let from = if end(self) { None } else { Some(self.literal()?) };
        if end(self) {
            let closed = self.is("..=");
            self.i += 1;
            let to = if matches!(self.t(), T::Int(_) | T::Float(..) | T::Id(_)) && !self.is_kw("if") || self.is("-") { Some(self.literal()?) } else { None };
            return Ok(Pat::Range(from, to, closed));
        }
        let from = from.unwrap();
        let Kind::Pick(ty, name, _) = &from.kind else { return Ok(Pat::Is(from)) };
        let (ty, name) = (ty.clone(), name.clone());
        let (mut fields, mut rest) = (Vec::new(), false);
        if self.sym("(") {
            while !self.sym(")") {
                if self.sym("..") {
                    rest = true;
                } else {
                    let p = self.pattern()?;
                    fields.push((fields.len().to_string(), p));
                }
                if !self.sym(",") {
                    self.need(")", "at the end of the pattern")?;
                    break;
                }
            }
        } else if self.sym("{") {
            while !self.sym("}") {
                if self.sym("..") {
                    rest = true;
                } else {
                    let n = self.id("a field")?;
                    let p = if self.sym(":") { self.pattern()? } else { Pat::Name(n.clone()) };
                    fields.push((n, p));
                }
                if !self.sym(",") {
                    self.need("}", "at the end of the pattern")?;
                    break;
                }
            }
        }
        Ok(Pat::Pick(pos, ty, name, fields, rest))
    }
    /// A number, a string or a name inside a pattern
    fn literal(&mut self) -> R<Expr> {
        let pos = self.pos();
        if self.sym("-") {
            let e = self.literal()?;
            return Ok(Expr { pos, kind: match e.kind {
                Kind::Int(x) => Kind::Int(-x),
                Kind::Float(x, y) => Kind::Float(-x, -y),
                _ => Kind::Neg(Box::new(e)),
            } });
        }
        if let T::Id(x) = self.t().clone() {
            self.i += 1;
            let mut path = vec![x];
            while self.is(":") && matches!(self.ahead(1), T::Sym(":")) {
                self.i += 2;
                path.push(self.id("this path")?);
            }
            return Ok(Expr { pos, kind: self.named(path) });
        }
        if !matches!(self.t(), T::Int(_) | T::Float(..) | T::Str(_)) {
            return self.fail("K002", "expected a pattern", "a pattern is a name, a number, a string, true, false, Some(..), None, Choice::Alternative or a tuple of patterns", "for anything else write `_`");
        }
        self.primary()
    }
    /// `Colour::Red` is an alternative. Of `std::f32::consts::PI` only the last name counts
    fn named(&self, mut path: Vec<String>) -> Kind {
        let name = path.pop().unwrap();
        let big = |x: &str| x.starts_with(|c: char| c.is_ascii_uppercase());
        match path.pop() {
            Some(ty) if big(&ty) && big(&name) => Kind::Pick(ty, name, Fill::None),
            // a method or a value of a shape, if it has one
            Some(ty) if big(&ty) => Kind::Name(format!("{ty}::{name}")),
            _ => Kind::Name(name),
        }
    }
    fn block(&mut self) -> R<Block> {
        self.need("{", "to open the body")?;
        let bare = std::mem::replace(&mut self.bare, false);
        let mut b = Block::default();
        while !self.sym("}") {
            if *self.t() == T::End {
                self.need("}", "at the end of the body")?;
            }
            let pos = self.pos();
            let kind = if self.kw("let") || self.is_kw("var") {
                let mut var = self.kw("var");
                // a name in capitals, also inside a tuple
                let big = |x: &str| x.starts_with(|c: char| c.is_ascii_uppercase());
                let some = |x: &str| ["Some", "None", "Ok", "Err"].contains(&x);
                let fails = match self.t() {
                    T::Id(x) => some(x) || big(x) && matches!(self.ahead(1), T::Sym(":")) && matches!(self.ahead(2), T::Sym(":")),
                    T::Sym("(") => (1..).map(|k| self.ahead(k)).take_while(|t| !matches!(t, T::Sym("=" | ";" | "{") | T::End)).scan(1, |deep, t| {
                        *deep += match t { T::Sym("(") => 1, T::Sym(")") => -1, _ => 0 };
                        (*deep > 0).then_some(t)
                    }).any(|t| matches!(t, T::Id(x) if big(x))),
                    _ => false,
                };
                if fails {
                    let p = self.pattern()?;
                    self.need("=", "after the pattern")?;
                    let e = self.expr()?;
                    if !self.kw("else") {
                        return self.fail("K002", "this `let` has no `else`", "it must say what to do when the pattern does not match", "let Some(x) = e else { continue };");
                    }
                    let b = self.block()?;
                    self.need(";", "at the end of the line")?;
                    Do::LetElse(p, e, b)
                } else {
                    var |= self.kw("mut");
                    let p = self.pat()?;
                    let t = if self.sym(":") { Some(self.ty()?) } else { None };
                    self.need("=", "after `let`")?;
                    let e = self.expr()?;
                    self.need(";", "at the end of the line")?;
                    Do::Let(p, var, t, e)
                }
            } else if self.kw("for") {
                Do::For(self.looped()?)
            } else if self.kw("while") {
                let c = self.cond()?;
                Do::While(c, self.block()?)
            } else if self.kw("loop") {
                Do::While(Cond::Yes(Expr { pos, kind: Kind::Bool(true) }), self.block()?)
            } else if self.is_kw("break") || self.is_kw("continue") {
                let k = if self.kw("break") { Do::Break } else { self.i += 1; Do::Continue };
                if !self.is("}") {
                    self.need(";", "at the end of the line")?;
                }
                k
            } else if self.kw("return") {
                let e = if self.is(";") || self.is("}") { None } else { Some(self.expr()?) };
                if !self.is("}") {
                    self.need(";", "at the end of the line")?;
                }
                Do::Return(e)
            } else if self.kw("must") {
                let e = self.expr()?;
                let mut say = None;
                if self.sym(",") {
                    if let T::Str(s) = self.t().clone() {
                        self.i += 1;
                        say = Some(s);
                    }
                }
                self.need(";", "at the end of the line")?;
                Do::Must(e, say)
            } else {
                // an if or a block at the start of a line ends there
                let braced = self.is_kw("if") || self.is_kw("match") || self.is("{");
                let e = if braced { self.primary()? } else { self.expr()? };
                if let Some(op) = self.set() {
                    let v = self.expr()?;
                    self.need(";", "at the end of the line")?;
                    Do::Set(e, op, v)
                } else if self.is("}") {
                    b.last = Some(Box::new(e));
                    continue;
                } else {
                    if !self.sym(";") && !braced {
                        self.need(";", "at the end of the line")?;
                    }
                    Do::Expr(e)
                }
            };
            b.stmts.push(Stmt { pos, kind });
        }
        self.bare = bare;
        Ok(b)
    }
    fn pat(&mut self) -> R<Pat> {
        self.kw("mut");
        if self.sym("(") || self.sym("[") {
            let mut v = vec![self.pat()?];
            while self.sym(",") {
                v.push(self.pat()?);
            }
            if !self.sym("]") {
                self.need(")", "at the end of the tuple")?;
            }
            return Ok(Pat::Tuple(v));
        }
        Ok(Pat::Name(self.id("a new value")?))
    }
    fn looped(&mut self) -> R<Loop> {
        let par = self.is_kw("par") && !matches!(self.ahead(1), T::Id(x) if x == "in");
        self.i += usize::from(par);
        let unroll = self.is_kw("unroll") && !matches!(self.ahead(1), T::Id(x) if x == "in");
        self.i += usize::from(unroll);
        let mut inout = self.is_kw("mut");
        let pat = self.pat()?;
        if !self.kw("in") {
            return self.fail("K002", "expected `in`", "the loop needs something to go over", "for i in 0..n { } or for x in xs { }");
        }
        if self.sym("&") {
            inout |= self.kw("mut");
        }
        let bare = std::mem::replace(&mut self.bare, true);
        let a = self.expr()?;
        let over = if self.is("..") || self.is("..=") {
            let closed = self.is("..=");
            self.i += 1;
            Over::Range(a, self.expr()?, closed)
        } else {
            Over::List(a)
        };
        self.bare = bare;
        Ok(Loop { par, unroll, pat, inout, over, body: self.block()? })
    }
    fn cond(&mut self) -> R<Cond> {
        let bare = std::mem::replace(&mut self.bare, true);
        let c = if self.kw("let") {
            let p = self.pattern()?;
            self.need("=", "after the pattern")?;
            Cond::Let(p, self.expr()?)
        } else {
            Cond::Yes(self.expr()?)
        };
        self.bare = bare;
        Ok(c)
    }
    pub fn expr(&mut self) -> R<Expr> {
        self.binary(0)
    }
    fn binary(&mut self, min: u8) -> R<Expr> {
        let mut a = self.unary_prefix()?;
        loop {
            let pos = self.pos();
            let T::Sym(s) = self.t() else { break };
            let s = *s;
            let (p, op) = match s {
                "|>" => (1, None),
                "??" => (2, None),
                "||" => (3, Some(Op::Or)),
                "&&" => (4, Some(Op::And)),
                "<" => (5, Some(Op::Lt)),
                "<=" => (5, Some(Op::Le)),
                ">" => (5, Some(Op::Gt)),
                ">=" => (5, Some(Op::Ge)),
                "==" => (5, Some(Op::Eq)),
                "!=" => (5, Some(Op::Ne)),
                "+" => (6, Some(Op::Add)),
                "-" => (6, Some(Op::Sub)),
                "*" => (7, Some(Op::Mul)),
                "/" => (7, Some(Op::Div)),
                "%" => (7, Some(Op::Rem)),
                _ => break,
            };
            if p <= min {
                break;
            }
            self.i += 1;
            let b = self.binary(p)?;
            let kind = match (op, s) {
                (Some(op), _) => Kind::Bin(op, Box::new(bare(a)), Box::new(bare(b))),
                (None, "??") => Kind::OrElse(Box::new(a), Box::new(b)),
                _ => match b.kind {
                    Kind::Name(f) => Kind::Call(f, vec![bare(a)], false),
                    Kind::Call(f, mut v, m) => {
                        v.insert(0, bare(a));
                        Kind::Call(f, v, m)
                    }
                    _ => return Err(Fail::new(b.pos, "K002", "expected the name of something to call after `|>`", "the result on the left is passed as the first argument", "x |> f or x |> f(y)")),
                },
            };
            a = Expr { pos, kind };
        }
        Ok(a)
    }
    fn unary_prefix(&mut self) -> R<Expr> {
        let pos = self.pos();
        if self.sym("-") {
            let e = self.unary_prefix()?;
            return Ok(Expr { pos, kind: match e.kind {
                Kind::Int(x) => Kind::Int(-x),
                Kind::Float(x, y) => Kind::Float(-x, -y),
                _ => Kind::Neg(Box::new(e)),
            } });
        }
        if self.sym("!") {
            return Ok(Expr { pos, kind: Kind::Not(Box::new(self.unary_prefix()?)) });
        }
        // a read-only * means nothing, and & only where a type says or keeps it
        if self.sym("&") {
            if self.kw("mut") {
                return Ok(Expr { pos, kind: Kind::Mut(Box::new(self.unary_prefix()?)) });
            }
            return Ok(Expr { pos, kind: Kind::Ref(Box::new(self.unary_prefix()?)) });
        }
        if self.sym("*") {
            return self.unary_prefix();
        }
        if self.sym("||") {
            return Ok(Expr { pos, kind: Kind::Lambda(Vec::new(), Box::new(self.expr()?)) });
        }
        if self.sym("|") {
            let mut v = Vec::new();
            while !self.sym("|") {
                v.push(self.id("a parameter")?);
                if self.sym(":") {
                    self.ty()?;
                }
                if !self.sym(",") {
                    self.need("|", "at the end of the parameters")?;
                    break;
                }
            }
            return Ok(Expr { pos, kind: Kind::Lambda(v, Box::new(self.expr()?)) });
        }
        let e = self.primary()?;
        self.postfix(e)
    }
    /// The inside of `json!( .. )`: `null`, `[..]`, `{ "key": value }`, or a value
    fn json(&mut self) -> R<Expr> {
        let pos = self.pos();
        let x = |kind| Expr { pos, kind };
        let pick = |a: &str, f: Fill| x(Kind::Pick("Json".into(), a.into(), f));
        if self.kw("null") {
            return Ok(pick("Null", Fill::None));
        }
        if self.sym("[") {
            let mut v = Vec::new();
            while !self.sym("]") {
                v.push(self.json()?);
                if !self.sym(",") {
                    self.need("]", "at the end of the list")?;
                    break;
                }
            }
            return Ok(pick("List", Fill::Tuple(vec![x(Kind::List(v))])));
        }
        if self.sym("{") {
            let mut v = Vec::new();
            while !self.sym("}") {
                let key = if let (T::Str(s), T::Sym(":")) = (self.t().clone(), self.ahead(1)) {
                    self.i += 1;
                    x(Kind::Str(s))
                } else {
                    self.need("(", "a key in quotes, or an expression in ( )")?;
                    let e = self.expr()?;
                    self.need(")", "after the key")?;
                    e
                };
                self.need(":", "after the key")?;
                v.push(x(Kind::Tuple(vec![key, self.json()?])));
                if !self.sym(",") {
                    self.need("}", "at the end of the object")?;
                    break;
                }
            }
            let map = if v.is_empty() { Vec::new() } else { vec![x(Kind::List(v))] };
            return Ok(pick("Map", Fill::Tuple(vec![x(Kind::Call("map".into(), map, false))])));
        }
        let e = self::bare(self.expr()?);
        // a number written here has all the digits of f64
        let e = if let Kind::Float(..) = e.kind { x(Kind::Call("f64".into(), vec![e], false)) } else { e };
        Ok(x(Kind::Call("to_json".into(), vec![e], false)))
    }
    fn args(&mut self) -> R<Vec<Expr>> {
        let bare = std::mem::replace(&mut self.bare, false);
        let mut v = Vec::new();
        while !self.sym(")") {
            v.push(self.expr()?);
            if !self.sym(",") {
                self.need(")", "at the end of the call")?;
                break;
            }
        }
        self.bare = bare;
        Ok(v)
    }
    fn postfix(&mut self, mut e: Expr) -> R<Expr> {
        loop {
            let pos = self.pos();
            if self.sym(".") {
                if let T::Int(k) = *self.t() {
                    self.i += 1;
                    e = Expr { pos, kind: Kind::Dot(Box::new(e), k.to_string()) };
                    continue;
                }
                // t.0.1 is read as the number 0.1
                if let T::Float(..) = *self.t() {
                    return self.fail("K002", "`.0.1` cannot be used", "it cannot be told apart from the number 0.1", "write (t.0).1, or split it with let (a, b) = t");
                }
                let n = self.id("a field")?;
                if self.sym("(") {
                    let mut v = vec![bare(e)];
                    v.extend(self.args()?.into_iter().map(bare));
                    e = Expr { pos, kind: Kind::Call(n, v, true) };
                } else {
                    e = Expr { pos, kind: Kind::Dot(Box::new(e), n) };
                }
            } else if self.is("[") {
                self.i += 1;
                let bare = std::mem::replace(&mut self.bare, false);
                let from = if self.is("..") { None } else { Some(Box::new(self.expr()?)) };
                let kind = if self.sym("..") {
                    let to = if self.is("]") { None } else { Some(Box::new(self.expr()?)) };
                    Kind::Slice(Box::new(e), from, to)
                } else {
                    Kind::At(Box::new(e), from.unwrap())
                };
                self.need("]", "at the end of the index")?;
                self.bare = bare;
                e = Expr { pos, kind };
            } else if self.is_kw("as") {
                self.i += 1;
                let t = self.ty()?;
                e = Expr { pos, kind: Kind::As(Box::new(e), t) };
            } else if self.sym("?") {
                e = Expr { pos, kind: Kind::Try(Box::new(e)) };
            } else {
                return Ok(e);
            }
        }
    }
    fn primary(&mut self) -> R<Expr> {
        let pos = self.pos();
        let k = |kind| Ok(Expr { pos, kind });
        match self.t().clone() {
            T::Int(x) => {
                self.i += 1;
                k(Kind::Int(x))
            }
            T::Float(x, y) => {
                self.i += 1;
                k(Kind::Float(x, y))
            }
            T::Str(x) => {
                self.i += 1;
                k(Kind::Str(x))
            }
            T::Sym("(") => {
                self.i += 1;
                let mut v = self.args()?;
                if v.len() == 1 {
                    return Ok(v.pop().unwrap());
                }
                k(Kind::Tuple(v))
            }
            T::Sym("{") => k(Kind::Block(self.block()?)),
            T::Sym("[") => {
                self.i += 1;
                let bare = std::mem::replace(&mut self.bare, false);
                let kind = if self.kw("for") {
                    let l = self.looped()?;
                    self.need("]", "at the end of the gathering loop")?;
                    Kind::Gather(Gather::List, Box::new(l))
                } else {
                    let mut v = Vec::new();
                    let mut fill = None;
                    while !self.sym("]") {
                        v.push(self.expr()?);
                        if self.sym(";") {
                            fill = Some(self.expr()?);
                            self.need("]", "at the end of the list")?;
                            break;
                        }
                        if !self.sym(",") {
                            self.need("]", "at the end of the list")?;
                            break;
                        }
                    }
                    match fill {
                        Some(n) => Kind::Fill(Box::new(v.pop().unwrap()), Box::new(n)),
                        None => Kind::List(v),
                    }
                };
                self.bare = bare;
                k(kind)
            }
            T::Id(x) => {
                self.i += 1;
                match x.as_str() {
                    "true" => return k(Kind::Bool(true)),
                    "false" => return k(Kind::Bool(false)),
                    "None" => return k(Kind::None),
                    "match" => {
                        let bare = std::mem::replace(&mut self.bare, true);
                        let e = self::bare(self.expr()?);
                        self.bare = bare;
                        return k(Kind::Match(Box::new(e), self.arms()?));
                    }
                    "matches" if self.is("!") && matches!(self.ahead(1), T::Sym("(")) => {
                        self.i += 2;
                        let bare = std::mem::replace(&mut self.bare, false);
                        let e = self.expr()?;
                        self.need(",", "before the pattern")?;
                        let p = self.pattern()?;
                        self.sym(",");
                        self.need(")", "at the end of matches!")?;
                        self.bare = bare;
                        return k(Kind::Is(Box::new(e), Box::new(p)));
                    }
                    "json" if self.is("!") && matches!(self.ahead(1), T::Sym("(")) => {
                        self.i += 2;
                        let bare = std::mem::replace(&mut self.bare, false);
                        let e = self.json()?;
                        self.sym(",");
                        self.need(")", "at the end of json!")?;
                        self.bare = bare;
                        return Ok(e);
                    }
                    "format" if self.is("!") && matches!(self.ahead(1), T::Sym("(")) => {
                        self.i += 2;
                        let T::Str(s) = self.t().clone() else {
                            return self.fail("K002", "format! starts with a string", "it says where the values go", "format!(\"{} of {}\", a, b)");
                        };
                        self.i += 1;
                        let mut v = Vec::new();
                        let bare = std::mem::replace(&mut self.bare, false);
                        while self.sym(",") && !self.is(")") {
                            let name = match (self.t().clone(), self.ahead(1)) { (T::Id(n), T::Sym("=")) => Some(n), _ => None };
                            self.i += if name.is_some() { 2 } else { 0 };
                            v.push((name, self.expr()?));
                        }
                        self.need(")", "at the end of format!")?;
                        self.bare = bare;
                        return k(Kind::Format(s, v));
                    }
                    "if" => {
                        let c = self.cond()?;
                        let a = self.block()?;
                        let b = if self.kw("else") {
                            if self.is_kw("if") {
                                let e = self.primary()?;
                                Some(Block { stmts: Vec::new(), last: Some(Box::new(e)) })
                            } else {
                                Some(self.block()?)
                            }
                        } else {
                            None
                        };
                        return k(Kind::If(Box::new(c), a, b));
                    }
                    _ => {}
                }
                // the names `f32::MAX`, `std::f32::consts::PI`
                let mut path = vec![x];
                while self.is(":") && matches!(self.ahead(1), T::Sym(":")) {
                    self.i += 2;
                    path.push(self.id("this path")?);
                }
                let picked = self.named(path);
                let x = match picked {
                    Kind::Pick(ty, name, _) => {
                        let fill = if self.sym("(") {
                            Fill::Tuple(self.args()?)
                        } else if self.is("{") && self.opens() {
                            self.i += 1;
                            let (v, base) = self.fields()?;
                            if base.is_some() {
                                return Err(Fail::new(pos, "K034", format!("`{ty}::{name}` cannot be filled from another value"), "the other value may hold another alternative", "write every field"));
                            }
                            Fill::Named(v)
                        } else {
                            Fill::None
                        };
                        return k(Kind::Pick(ty, name, fill));
                    }
                    Kind::Name(x) => x,
                    _ => unreachable!(),
                };
                if self.is("(") {
                    let g = match x.as_str() {
                        "any" => Some(Gather::Any),
                        "all" => Some(Gather::All),
                        "sum" => Some(Gather::Sum),
                        "min" => Some(Gather::Min),
                        "max" => Some(Gather::Max),
                        "count" => Some(Gather::Count),
                        "first" => Some(Gather::First),
                        _ => None,
                    };
                    if let (Some(g), T::Id(f)) = (g, self.ahead(1)) {
                        if f == "for" {
                            self.i += 2;
                            let bare = std::mem::replace(&mut self.bare, false);
                            let l = self.looped()?;
                            self.need(")", "at the end of the gathering loop")?;
                            self.bare = bare;
                            return k(Kind::Gather(g, Box::new(l)));
                        }
                    }
                    self.i += 1;
                    let v = self.args()?;
                    // `Some(&x)` holds the way to `x`. A call takes everything that way
                    let v = if x == "Some" { v } else { v.into_iter().map(bare).collect() };
                    return k(Kind::Call(x, v, false));
                }
                if x.starts_with(|c: char| c.is_ascii_uppercase()) && !x.contains(':') && self.is("{") && self.opens() {
                    self.i += 1;
                    let (v, base) = self.fields()?;
                    return k(Kind::Shape(x, v, base));
                }
                k(Kind::Name(x))
            }
            _ => {
                let prev = self.prev();
                self.fail("K002", "expected a value", format!("there is nothing to compute after `{prev}`"), "write a value or a name")
            }
        }
    }
    /// Whether the `{` here opens the fields of a shape: not in `if x {`
    fn opens(&self) -> bool {
        !self.bare || (matches!(self.ahead(1), T::Id(_)) && matches!(self.ahead(2), T::Sym(":" | ",")) && !matches!((self.ahead(2), self.ahead(3)), (T::Sym(":"), T::Sym(":"))))
    }
    /// The fields after `{` and what `..` copies the rest from
    fn fields(&mut self) -> R<(Vec<(String, Expr)>, Option<Box<Expr>>)> {
        let bare = std::mem::replace(&mut self.bare, false);
        let (mut v, mut base) = (Vec::new(), None);
        while !self.sym("}") {
            if self.sym("..") {
                base = Some(Box::new(self.expr()?));
                self.sym(",");
                self.need("}", "at the end of the shape")?;
                break;
            }
            let p = self.pos();
            let n = self.id("a field")?;
            let e = if self.sym(":") { self.expr()? } else { Expr { pos: p, kind: Kind::Name(n.clone()) } };
            v.push((n, e));
            if !self.sym(",") {
                self.need("}", "at the end of the shape")?;
                break;
            }
        }
        self.bare = bare;
        Ok((v, base))
    }
}

/// Without the `&` in front, where it says nothing
pub fn bare(e: Expr) -> Expr {
    if let Kind::Ref(e) = e.kind { *e } else { e }
}

/// The closest name, or none when more than three letters differ.
pub fn near(x: &str, all: &[String]) -> Option<String> {
    let far = |a: &str, b: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut r: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut q = vec![i];
            for j in 1..=b.len() {
                q.push((r[j] + 1).min(q[j - 1] + 1).min(r[j - 1] + usize::from(a[i - 1] != b[j - 1])));
            }
            r = q;
        }
        r[b.len()]
    };
    all.iter().map(|y| (far(x, y), y)).filter(|(k, y)| *k <= 3 && *k * 2 < y.len().max(2)).min().map(|x| x.1.clone())
}

/// The expressions directly in this one, also those in the lines of its blocks
pub fn inside<'a>(e: &'a Expr, f: &mut impl FnMut(&'a Expr)) {
    fn cond<'a>(c: &'a Cond, f: &mut impl FnMut(&'a Expr)) {
        let (Cond::Yes(e) | Cond::Let(_, e)) = c;
        f(e);
    }
    fn looped<'a>(l: &'a Loop, f: &mut impl FnMut(&'a Expr)) {
        match &l.over {
            Over::Range(a, b, _) => [a, b].into_iter().for_each(&mut *f),
            Over::List(a) => f(a),
        }
        block(&l.body, f);
    }
    fn block<'a>(b: &'a Block, f: &mut impl FnMut(&'a Expr)) {
        for s in &b.stmts {
            match &s.kind {
                Do::Let(_, _, _, e) | Do::Must(e, _) | Do::Expr(e) => f(e),
                Do::LetElse(_, e, b) => { f(e); block(b, f); }
                Do::Set(a, _, b) => [a, b].into_iter().for_each(&mut *f),
                Do::For(l) => looped(l, f),
                Do::While(c, b) => { cond(c, f); block(b, f); }
                Do::Return(e) => e.iter().for_each(&mut *f),
                Do::Break | Do::Continue => {}
            }
        }
        b.last.iter().for_each(|e| f(e));
    }
    match &e.kind {
        Kind::Int(_) | Kind::Float(..) | Kind::Bool(_) | Kind::Str(_) | Kind::Name(_) | Kind::None | Kind::Zero => {}
        Kind::Neg(a) | Kind::Not(a) | Kind::Dot(a, _) | Kind::Is(a, _) | Kind::Mut(a) | Kind::Ref(a) | Kind::Lambda(_, a) | Kind::As(a, _) | Kind::Try(a) => f(a),
        Kind::Bin(_, a, b) | Kind::OrElse(a, b) | Kind::At(a, b) | Kind::Fill(a, b) => { f(a); f(b); }
        Kind::Call(_, v, _) | Kind::Tuple(v) | Kind::List(v) | Kind::Pick(_, _, Fill::Tuple(v)) => v.iter().for_each(f),
        Kind::Slice(a, i, j) => { f(a); i.iter().chain(j).for_each(|e| f(e)); }
        Kind::Gather(_, l) => looped(l, f),
        Kind::Shape(_, v, b) => { v.iter().for_each(|x| f(&x.1)); b.iter().for_each(|e| f(e)); }
        Kind::If(c, a, b) => { cond(c, f); block(a, f); b.iter().for_each(|b| block(b, f)); }
        Kind::Match(e, v) => {
            f(e);
            for a in v {
                a.guard.iter().for_each(&mut *f);
                block(&a.body, f);
            }
        }
        Kind::Pick(_, _, Fill::Named(v)) => v.iter().for_each(|x| f(&x.1)),
        Kind::Pick(_, _, Fill::None) => {}
        Kind::Block(b) => block(b, f),
        Kind::Format(_, v) => v.iter().for_each(|x| f(&x.1)),
    }
}
