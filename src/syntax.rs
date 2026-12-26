//! Reads text into a tree. There are only six top-level words: value, way, ask, fact, step, check.
use crate::Fail;

/// A place in the text: file number and byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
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
    Block(Block),
    Mut(Box<Expr>),
    Lambda(Vec<String>, Box<Expr>),
    As(Box<Expr>, Ty),
}

#[derive(Clone, Debug)]
pub enum Cond {
    Yes(Expr),
    /// `if let Some(p) = e`
    Some(Pat, Expr),
}

#[derive(Clone, Debug)]
pub enum Pat {
    Name(String),
    Tuple(Vec<Pat>),
}

#[derive(Clone, Debug)]
pub struct Loop {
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
    /// `let Some(x) = e else { .. };`
    LetSome(Pat, Expr, Block),
    Set(Expr, Option<Op>, Expr),
    For(Loop),
    While(Cond, Block),
    Break,
    Continue,
    Return(Option<Expr>),
    Must(Expr, Option<String>),
    Expr(Expr),
}

/// One declaration. `text` is the original source, used for keys.
#[derive(Clone, Debug)]
pub struct Decl {
    pub pos: Pos,
    pub name: String,
    pub what: What,
}

#[derive(Clone, Debug)]
pub struct Value {
    pub params: Vec<Param>,
    pub ret: Option<Ty>,
    pub life: String,
    pub kept: bool,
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
    Value(Value),
    Way(Way),
    /// condition, number, unit
    Ask(Vec<(String, Option<Expr>)>),
    Fact(Vec<(String, Option<Expr>)>),
    Step(Vec<String>, Vec<String>, Block),
    Check(Block),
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
const WORDS: [&str; 6] = ["value", "way", "ask", "fact", "step", "check"];

type R<X> = Result<X, Fail>;

pub struct Parser {
    toks: Vec<(T, u32)>,
    i: usize,
    file: u16,
    /// Inside `if x {`, `name {` is not read as a shape.
    bare: bool,
}

pub fn read(file: u16, src: &str) -> R<Vec<Decl>> {
    let mut p = Parser { toks: lex(file, src)?, i: 0, file, bare: false };
    let mut out = Vec::new();
    while p.toks[p.i].0 != T::End {
        out.push(p.decl()?);
    }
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
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && word(b[i]) {
                i += 1;
            }
            out.push((T::Id(s[at..i].into()), at as u32));
        } else if c.is_ascii_digit() {
            let mut real = false;
            while i < b.len() {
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
            for tail in ["f32", "i64", "usize", "u32", "i32"] {
                if s[i..].starts_with(tail) {
                    real |= tail == "f32";
                    i += tail.len();
                    break;
                }
            }
            out.push((if real { T::Float(text.parse().unwrap(), text.parse().unwrap()) } else { T::Int(text.parse().map_err(|_| Fail::new(Pos { file, at: at as u32 }, "K001", "number too large", "integers have at most 64 bits", "use a smaller number"))?) }, at as u32));
        } else if c == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += 1;
            }
            out.push((T::Str(s[at + 1..i.min(b.len())].into()), at as u32));
            i += 1;
        } else if let Some(x) = SYM.iter().find(|x| s[i..].starts_with(**x)) {
            out.push((T::Sym(x), at as u32));
            i += x.len();
        } else {
            return Err(Fail::new(Pos { file, at: at as u32 }, "K001", "unreadable character", "names use only ASCII letters, digits and `_`", "remove this character"));
        }
    }
    out.push((T::End, s.len().saturating_sub(1) as u32));
    Ok(out)
}

impl Parser {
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
                    _ => return self.fail("K002", "there are no fixed-length lists", "two f32 are a v2, three are a v3, everything else is [T]", "write [T]"),
                }
            } else {
                self.need("]", "at the end of the list type")?;
                Ty::List(Box::new(t))
            }
        } else if self.sym("(") {
            let mut v = vec![self.ty()?];
            while self.sym(",") {
                v.push(self.ty()?);
            }
            self.need(")", "at the end of the tuple type")?;
            Ty::Tuple(v)
        } else {
            let n = self.id("a type")?;
            match n.as_str() {
                "V" | "point" | "dir" => Ty::Name("v3".into()),
                "usize" | "u32" | "i32" | "i64" | "u64" => Ty::Name("int".into()),
                "Option" | "Vec" if self.sym("<") => {
                    let t = self.ty()?;
                    self.need(">", "at the end of the type")?;
                    if n == "Vec" { Ty::List(Box::new(t)) } else { Ty::Opt(Box::new(t)) }
                }
                _ => Ty::Name(n),
            }
        };
        while self.sym("?") {
            t = Ty::Opt(Box::new(t));
        }
        Ok(t)
    }
    fn params(&mut self, end: &str) -> R<Vec<(Param, Option<Expr>)>> {
        let mut v = Vec::new();
        while !self.sym(end) {
            let mut inout = self.kw("mut");
            let name = self.id("a parameter")?;
            self.need(":", "after the name")?;
            if self.sym("&") {
                inout |= self.kw("mut");
            }
            let ty = self.ty()?;
            let default = if self.sym("=") { Some(self.expr()?) } else { None };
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
            "value" => {
                let name = self.id("a value")?;
                if self.sym("{") {
                    return Ok(Decl { pos, name, what: What::Shape(self.params("}")?) });
                }
                let params = if self.sym("(") { self.params(")")?.into_iter().map(|p| p.0).collect() } else { Vec::new() };
                let ret = if self.sym("->") { Some(self.ty()?) } else { None };
                // unless told otherwise, a value is stored and must match to the bit
                let life = ["store", "tick", "frame"].into_iter().find(|x| self.kw(x)).unwrap_or("store").to_string();
                let kept = self.kw("kept");
                let open = self.i;
                self.need("{", "to open the body of the value")?;
                let mut v = Value { params, ret, life, kept, reads: Vec::new(), truth: None, same: None, same_said: false };
                if !self.is("}") && !["reads", "truth", "same"].iter().any(|x| self.is_kw(x)) {
                    // when there is only one way to compute it, the body is written directly
                    self.i = open;
                    v.truth = Some(self.block()?);
                    v.same_said = true;
                    return Ok(Decl { pos, name, what: What::Value(v) });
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
                Ok(Decl { pos, name, what: What::Value(v) })
            }
            "way" => {
                let value = self.id("a value")?;
                self.need(".", "before the name of the way")?;
                let name = self.id("a way")?;
                let mut w = Way { value, trial: false, outside: false, using: None, body: None };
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
                Ok(Decl { pos, name, what: What::Way(w) })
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
                Ok(Decl { pos, name, what: if word == "ask" { What::Ask(v) } else { What::Fact(v) } })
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
                Ok(Decl { pos, name, what: What::Step(r, w, self.block()?) })
            }
            "check" => {
                let name = self.id("a check")?;
                Ok(Decl { pos, name, what: What::Check(self.block()?) })
            }
            x => {
                let fix = match x {
                    "fn" | "func" | "def" | "function" | "pub" => "value name(params) -> type { .. }".into(),
                    "struct" | "class" | "type" | "enum" => "value name { field: type, }".into(),
                    "let" | "const" | "static" => "value name -> type { expr }".into(),
                    "test" | "assert" | "mod" => "check name { .. must condition; }".into(),
                    _ => near(x, &WORDS.map(String::from)).map_or("use one of the six".into(), |y| format!("change it to `{y}`")),
                };
                Err(Fail::new(pos, "K004", format!("`{x}` does not start a declaration"), "the only top-level words are value, way, ask, fact, step, check", fix))
            }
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
                if self.is_kw("Some") {
                    self.i += 1;
                    self.need("(", "after Some")?;
                    let p = self.pat()?;
                    self.need(")", "at the end of Some")?;
                    self.need("=", "after `let Some(..)`")?;
                    let e = self.expr()?;
                    if !self.kw("else") {
                        return self.fail("K002", "`let Some(..)` has no `else`", "it must say what to do when there is no value", "let Some(x) = e else { continue };");
                    }
                    let b = self.block()?;
                    self.need(";", "at the end of the line")?;
                    Do::LetSome(p, e, b)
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
                let braced = self.is_kw("if") || self.is("{");
                let e = if braced { self.primary()? } else { self.expr()? };
                let set = [("=", None), ("+=", Some(Op::Add)), ("-=", Some(Op::Sub)), ("*=", Some(Op::Mul)), ("/=", Some(Op::Div))].into_iter().find(|(s, _)| self.is(s));
                if let Some((_, op)) = set {
                    self.i += 1;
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
        Ok(Loop { pat, inout, over, body: self.block()? })
    }
    fn cond(&mut self) -> R<Cond> {
        let bare = std::mem::replace(&mut self.bare, true);
        let c = if self.kw("let") {
            if !self.kw("Some") {
                return self.fail("K002", "only `Some(name)` can follow `if let`", "it is only for taking out a value that may be missing", "if let Some(x) = e { }");
            }
            self.need("(", "after Some")?;
            let p = self.pat()?;
            self.need(")", "at the end of Some")?;
            self.need("=", "after Some")?;
            Cond::Some(p, self.expr()?)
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
                (Some(op), _) => Kind::Bin(op, Box::new(a), Box::new(b)),
                (None, "??") => Kind::OrElse(Box::new(a), Box::new(b)),
                _ => match b.kind {
                    Kind::Name(f) => Kind::Call(f, vec![a], false),
                    Kind::Call(f, mut v, m) => {
                        v.insert(0, a);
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
        // a read-only & and * mean nothing: a value is always a value
        if self.sym("&") {
            if self.kw("mut") {
                return Ok(Expr { pos, kind: Kind::Mut(Box::new(self.unary_prefix()?)) });
            }
            return self.unary_prefix();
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
                    self.sym("&");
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
                    let mut v = vec![e];
                    v.extend(self.args()?);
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
                let mut x = x;
                while self.is(":") && matches!(self.ahead(1), T::Sym(":")) {
                    self.i += 2;
                    x = self.id("this path")?;
                }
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
                    return k(Kind::Call(x, self.args()?, false));
                }
                let shape = x.starts_with(|c: char| c.is_ascii_uppercase()) && self.is("{") && (!self.bare || (matches!(self.ahead(1), T::Id(_)) && matches!(self.ahead(2), T::Sym(":" | ","))));
                if shape {
                    self.i += 1;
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
