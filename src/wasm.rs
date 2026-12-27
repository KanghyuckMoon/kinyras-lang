//! Kinyras in a web page. When this crate itself is built for WebAssembly there is no machine code to make, so `jit` hands its functions
//! to this module, which writes them as WebAssembly. The page turns them into something that runs (`web/kinyras.js`).
//!
//! It stands in for `cranelift_jit::JITModule`, so that `jit` is the same for both. Places are 64 bits wide there and here: only the last
//! step to memory cuts them to 32. The made code shares memory, table and stack with this program, so both can call each other.
//!
//! The way back from jumps to `block`, `loop` and `if` follows Ramsey, "Beyond Relooper" (ICFP 2022). It works for every program whose
//! loops have one entry, and Kinyras has no `goto`.
use crate::rt::{self, List};
use crate::tir::{Shape, Type};
use cranelift::codegen::Context;
use cranelift::codegen::dominator_tree::DominatorTree;
use cranelift::codegen::flowgraph::ControlFlowGraph;
use cranelift::codegen::ir::{self, ExtFuncData, ExternalName, FuncRef, Function, Inst, InstructionData, Opcode, UserExternalName, Value, ValueDef};
use cranelift::codegen::isa::{CallConv, TargetFrontendConfig};
use cranelift::prelude::{Block, FloatCC, IntCC, Signature, types};
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_encoder::{BlockType, CodeSection, ConstExpr, ElementSection, Elements, Encode, EntityType, FunctionSection, GlobalType, ImportSection, Instruction as I, MemArg, MemoryType, RefType, TableType, TypeSection, ValType};

/// What the page does for this program
mod page {
    #[link(wasm_import_module = "kin")]
    unsafe extern "C" {
        /// Room for `n` more functions in the table. Gives the first
        pub fn room(n: u32) -> u32;
        /// Makes this module ready to run. It puts its functions into the table itself
        pub fn link(p: *const u8, n: usize);
        /// Leaves everything that is running
        pub fn leave() -> !;
    }
}

thread_local! {
    static FAILED: RefCell<Option<rt::Failure>> = const { RefCell::new(None) };
}
/// Takes the place of parking a thread: the page catches this, puts the stack back and asks for `failure`
pub fn stop(f: rt::Failure) -> ! {
    FAILED.set(Some(f));
    unsafe { page::leave() }
}
/// Why the last run stopped. Forgets what that run was in the middle of
pub fn failure() -> Option<rt::Failure> {
    let f = FAILED.take();
    rt::reset();
    f
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FuncId(u32);
impl FuncId {
    pub fn as_u32(self) -> u32 {
        self.0
    }
}
pub enum Linkage {
    Local,
}

/// A function of this program that made code calls: its place in the table and its type
#[derive(Clone)]
struct Known {
    at: u32,
    takes: Vec<ValType>,
    gives: Option<ValType>,
}
pub struct JITModule {
    sigs: Vec<Signature>,
    /// Places in the table. 0: not made yet
    slots: Vec<u32>,
    new: Vec<(FuncId, Function)>,
    known: HashMap<u32, Known>,
    bitrev: Known,
    /// Size of all code made so far
    pub bytes: usize,
}

impl Default for JITModule {
    fn default() -> Self {
        let mut all = known();
        let bitrev = all.remove(&(bitrev as *const u8 as u32)).unwrap();
        JITModule { sigs: Vec::new(), slots: Vec::new(), new: Vec::new(), known: all, bitrev, bytes: 0 }
    }
}
impl JITModule {
    pub fn make_signature(&self) -> Signature {
        Signature::new(CallConv::SystemV)
    }
    pub fn make_context(&self) -> Context {
        Context::new()
    }
    pub fn clear_context(&self, c: &mut Context) {
        c.clear();
    }
    pub fn target_config(&self) -> TargetFrontendConfig {
        TargetFrontendConfig { default_call_conv: CallConv::SystemV, pointer_width: target_lexicon::PointerWidth::U64, page_size_align_log2: 16 }
    }
    pub fn declare_function(&mut self, _: &str, _: Linkage, s: &Signature) -> Result<FuncId, String> {
        self.declare_anonymous_function(s)
    }
    pub fn declare_anonymous_function(&mut self, s: &Signature) -> Result<FuncId, String> {
        self.sigs.push(s.clone());
        self.slots.push(0);
        Ok(FuncId(self.sigs.len() as u32 - 1))
    }
    pub fn declare_func_in_func(&self, id: FuncId, f: &mut Function) -> FuncRef {
        let signature = f.import_signature(self.sigs[id.0 as usize].clone());
        let name = f.declare_imported_user_function(UserExternalName::new(0, id.0));
        f.import_function(ExtFuncData { name: ExternalName::user(name), signature, colocated: true, patchable: false })
    }
    pub fn define_function(&mut self, id: FuncId, c: &mut Context) -> Result<(), String> {
        self.new.push((id, std::mem::replace(&mut c.func, Function::new())));
        Ok(())
    }
    pub fn get_finalized_function(&self, id: FuncId) -> *const u8 {
        self.slots[id.0 as usize] as *const u8
    }
    /// Everything defined since the last time becomes one module
    pub fn finalize_definitions(&mut self) -> Result<(), String> {
        let new = std::mem::take(&mut self.new);
        if new.is_empty() {
            return Ok(());
        }
        let first = unsafe { page::room(new.len() as u32) };
        for (i, (id, _)) in new.iter().enumerate() {
            self.slots[id.0 as usize] = first + i as u32;
        }
        let mut kinds = Kinds::default();
        let (mut funcs, mut code) = (FunctionSection::new(), CodeSection::new());
        for (_, f) in &new {
            let s = &f.signature;
            funcs.function(kinds.of(s.params.iter().map(|p| val(p.value_type)).collect(), s.returns.iter().map(|p| val(p.value_type)).collect()));
            code.function(&body(f, self, first, new.len() as u32, &mut kinds)?);
        }
        let mut imports = ImportSection::new();
        imports.import("e", "m", MemoryType { minimum: 1, maximum: None, memory64: false, shared: false, page_size_log2: None });
        imports.import("e", "t", TableType { element_type: RefType::FUNCREF, table64: false, minimum: 1, maximum: None, shared: false });
        imports.import("e", "s", EntityType::Global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }));
        let mut table = ElementSection::new();
        table.active(None, &ConstExpr::i32_const(first as i32), Elements::Functions((0..new.len() as u32).collect::<Vec<_>>().into()));
        let mut m = wasm_encoder::Module::new();
        m.section(&kinds.section).section(&imports).section(&funcs).section(&table).section(&code);
        let m = m.finish();
        self.bytes += m.len();
        unsafe { page::link(m.as_ptr(), m.len()) }
        Ok(())
    }
}
#[derive(Default)]
struct Kinds {
    section: TypeSection,
    had: HashMap<(Vec<ValType>, Vec<ValType>), u32>,
}
impl Kinds {
    fn of(&mut self, takes: Vec<ValType>, gives: Vec<ValType>) -> u32 {
        let n = self.had.len() as u32;
        *self.had.entry((takes, gives)).or_insert_with_key(|(a, b)| {
            self.section.ty().function(a.iter().copied(), b.iter().copied());
            n
        })
    }
}

/// Numbers narrower than 32 bits are held in 32, with zeros above
fn val(t: types::Type) -> ValType {
    match t {
        types::I64 => ValType::I64,
        types::F32 => ValType::F32,
        types::F64 => ValType::F64,
        _ => ValType::I32,
    }
}

/// A list of places written by made code: 8 bytes each. This program reads 4
unsafe fn places(p: *const u64, n: usize) -> Vec<*const u8> {
    (0..n).map(|i| unsafe { p.add(i).read_unaligned() } as usize as *const u8).collect()
}
extern "C" fn call_outside(k: i64, a: *const u64, n: i64, out: *mut u8) {
    let a = unsafe { places(a, n as usize) };
    rt::call_outside(k, a.as_ptr(), n, out);
}
extern "C" fn step(k: i64, a: *const u64, n: i64, out: *mut u8) {
    let a = unsafe { places(a, n as usize) };
    crate::memo::step(k, a.as_ptr(), n, out);
}
extern "C" fn keyed(what: i64, t: *const Type, a: *const u64, out: *mut u8) {
    use crate::tir::Keyed;
    let n = if what == Keyed::Of as i64 { 1 } else if what == Keyed::Remove as i64 { 2 } else { 3 };
    let a = unsafe { places(a, n) };
    rt::keyed(what, t, a.as_ptr().cast(), out);
}
extern "C" fn text(op: i64, a: *const u64, out: *mut u8) {
    let a = unsafe { places(a, crate::text::OPS[op as usize].takes.len()) };
    crate::text::run(op, a.as_ptr(), out);
}
extern "C" fn format(f: *const crate::text::Format, a: *const u64, out: *mut u8) {
    let a = unsafe { places(a, (*f).types.len()) };
    crate::text::format(f, a.as_ptr(), out);
}
extern "C" fn data(way: i64, t: *const Type, a: *const u64, out: *mut u8) {
    // the value or text, then the defaults of what is read or written
    let (shapes, t_): (&[Shape], &Type) = (&rt::world().shapes, unsafe { &*t });
    let held = |t: &Type| crate::serial::given(t, shapes).len();
    let n = 1 + match t_ { Type::Shape(i) => held(t_).max(shapes[*i].fields.get(1).map_or(0, |f| held(&f.1))), _ => held(t_) };
    let a = unsafe { places(a, n) };
    crate::serial::data(way, t, a.as_ptr(), out);
}
extern "C" fn bitrev(x: i64) -> i64 {
    x.reverse_bits()
}

trait Wire {
    const T: ValType;
}
impl Wire for i64 { const T: ValType = ValType::I64; }
impl Wire for f32 { const T: ValType = ValType::F32; }
impl Wire for f64 { const T: ValType = ValType::F64; }
impl<X> Wire for *const X { const T: ValType = ValType::I32; }
impl<X> Wire for *mut X { const T: ValType = ValType::I32; }
trait Gives {
    const T: Option<ValType>;
}
impl Gives for () { const T: Option<ValType> = None; }
impl<X: Wire> Gives for X { const T: Option<ValType> = Some(<X as Wire>::T); }
trait Callable {
    fn known(self) -> Known;
}
macro_rules! callable {
    ($($($a:ident)*;)*) => { $(impl<R: Gives, $($a: Wire),*> Callable for extern "C" fn($($a),*) -> R {
        fn known(self) -> Known { Known { at: self as usize as u32, takes: vec![$($a::T),*], gives: R::T } }
    })* };
}
callable! { A; A B; A B C; A B C D; A B C D E; A B C D E F; }

/// All of the runtime that made code calls, by its place in the table
fn known() -> HashMap<u32, Known> {
    let mut m = HashMap::new();
    macro_rules! add {
        ($($f:path: $($a:ident)*;)*) => { $( m.insert($f as *const u8 as u32, ($f as extern "C" fn($(add!(@ $a)),*) -> _).known()); )* };
        (@ $a:ident) => { _ };
    }
    add! {
        rt::alloc: a; rt::grow: a b c; rt::copy_bytes: a b c; rt::reverse: a b; rt::text_order: a b; rt::sort_by: a b c d; rt::deep_copy: a b c; rt::same: a b c;
        rt::fail: a b c; rt::must: a b c; rt::made: a; rt::cuts: a b c; rt::item: a b c; rt::powi: a b; rt::rng: a b c; rt::rand: a;
        rt::sin64: a; rt::cos64: a; rt::tan64: a; rt::asin64: a; rt::acos64: a; rt::atan64: a; rt::exp64: a; rt::exp2_64: a; rt::ln_1p_64: a; rt::log2_64: a;
        rt::exp_m1_64: a; rt::ln64: a; rt::round64: a; rt::atan264: a b; rt::powf64: a b; rt::hypot64: a b;
        rt::sin: a; rt::cos: a; rt::tan: a; rt::asin: a; rt::acos: a; rt::atan: a; rt::exp: a; rt::exp2: a; rt::ln_1p: a; rt::log2: a; rt::exp_m1: a; rt::ln: a;
        rt::round: a; rt::atan2: a b; rt::powf: a b; rt::hypot: a b; rt::rem: a b; rt::rem_euclid: a b;
        crate::par::together: a b c d e f; bitrev: a;
    }
    // these are given a list of places
    macro_rules! instead {
        ($($f:path => $g:path: $($a:ident)*;)*) => { $( m.insert($f as *const u8 as u32, ($g as extern "C" fn($(add!(@ $a)),*) -> _).known()); )* };
    }
    instead! {
        rt::call_outside => call_outside: a b c d; crate::memo::step => step: a b c d; rt::keyed => keyed: a b c d;
        crate::text::run => text: a b c; crate::text::format => format: a b c; crate::serial::data => data: a b c d;
    }
    m
}

/// Calls the door of a value
///
/// # Safety
/// `door` must come from `Image::door`, and `args` hold as many places as the value takes.
pub unsafe fn enter(door: usize, out: *mut u8, args: *const *const u8, n: usize) {
    let args: Vec<u64> = (0..n).map(|i| unsafe { args.add(i).read() } as usize as u64).collect();
    let d: extern "C" fn(u64, u64) = unsafe { std::mem::transmute(door) };
    d(out as usize as u64, args.as_ptr() as usize as u64);
}
/// Runs one item of a `for par`
///
/// # Safety
/// `item` must be the code that `par::together` was given, with its `env`.
pub unsafe fn item(item: *const u8, env: *const u8, i: i64, list: *mut List) {
    let f: extern "C" fn(u64, i64, u64) = unsafe { std::mem::transmute(item) };
    f(env as usize as u64, i, list as usize as u64);
}

#[derive(Clone, Copy, PartialEq)]
enum Around {
    /// Leaving it goes on with this block
    Before(Block),
    /// Leaving it starts this block again
    Loop(Block),
    If,
}
struct Body<'a> {
    f: &'a Function,
    m: &'a JITModule,
    kinds: &'a mut Kinds,
    /// The functions of this module are at these places of the table
    first: u32,
    count: u32,
    tree: DominatorTree,
    /// The place of each block in reverse postorder
    order: HashMap<Block, usize>,
    /// Blocks that several jumps go forward to
    merge: Vec<Block>,
    heads: Vec<Block>,
    /// Instructions that are written where their only answer is used
    late: Vec<bool>,
    uses: Vec<u32>,
    names: HashMap<Value, u32>,
    kept: Vec<ValType>,
    params: u32,
    slots: Vec<u32>,
    frame: u32,
    /// The local that holds the start of the stack slots
    base: u32,
    around: Vec<Around>,
    out: Vec<u8>,
}

fn body(f: &Function, m: &JITModule, first: u32, count: u32, kinds: &mut Kinds) -> Result<wasm_encoder::Function, String> {
    let cfg = ControlFlowGraph::with_function(f);
    let tree = DominatorTree::with_function(f, &cfg);
    let order: HashMap<Block, usize> = tree.cfg_rpo().enumerate().map(|(i, b)| (*b, i)).collect();
    let (mut merge, mut heads) = (Vec::new(), Vec::new());
    for b in tree.cfg_rpo() {
        let mut ahead = 0;
        for p in cfg.pred_iter(*b).filter(|p| order.contains_key(&p.block)) {
            // a jump whose two sides go to the same block is one instruction
            let n = f.dfg.insts[p.inst].branch_destination(&f.dfg.jump_tables, &f.dfg.exception_tables).iter().filter(|c| c.block(&f.dfg.value_lists) == *b).count();
            if order[&p.block] < order[b] {
                ahead += n;
            } else if !tree.block_dominates(*b, p.block) {
                return Err("a loop with two entries".into());
            } else if !heads.contains(b) {
                heads.push(*b);
            }
        }
        if ahead > 1 {
            merge.push(*b);
        }
    }
    let mut frame = 0u32;
    let slots = f.sized_stack_slots.values().map(|s| { let at = frame; frame += (s.size + 7) & !7; at }).collect();
    let entry = f.layout.entry_block().unwrap();
    let params = f.dfg.block_params(entry);
    let mut x = Body {
        f, m, kinds, first, count, tree, order, merge, heads, late: vec![false; f.dfg.num_insts()], uses: vec![0; f.dfg.num_values()], names: HashMap::new(), kept: Vec::new(),
        params: params.len() as u32, slots, frame: (frame + 15) & !15, base: 0, around: Vec::new(), out: Vec::new(),
    };
    params.iter().enumerate().for_each(|(i, p)| { x.names.insert(*p, i as u32); });
    if x.frame > 0 {
        x.base = x.scratch(ValType::I32);
        let (frame, base) = (x.frame as i32, x.base);
        x.put(I::GlobalGet(0)).put(I::I32Const(frame)).put(I::I32Sub).put(I::LocalTee(base)).put(I::GlobalSet(0));
    }
    x.plan();
    x.block(entry)?;
    x.put(I::Unreachable).put(I::End);
    let mut out = wasm_encoder::Function::new_with_locals_types(x.kept);
    out.raw(x.out);
    Ok(out)
}

fn constant(o: Opcode) -> bool {
    matches!(o, Opcode::Iconst | Opcode::F32const | Opcode::F64const | Opcode::StackAddr | Opcode::FuncAddr)
}
fn acts(o: Opcode) -> bool {
    matches!(o, Opcode::Store | Opcode::Call | Opcode::CallIndirect | Opcode::Sdiv | Opcode::Srem) || o.is_terminator()
}

impl Body<'_> {
    fn put(&mut self, i: I) -> &mut Self {
        i.encode(&mut self.out);
        self
    }
    fn scratch(&mut self, t: ValType) -> u32 {
        self.kept.push(t);
        self.params + self.kept.len() as u32 - 1
    }
    fn name(&mut self, v: Value) -> u32 {
        if let Some(n) = self.names.get(&v) {
            return *n;
        }
        let n = self.scratch(val(self.f.dfg.value_type(v)));
        self.names.insert(v, n);
        n
    }
    fn inst(&self, v: Value) -> Option<Inst> {
        match self.f.dfg.value_def(v) {
            ValueDef::Result(i, _) => Some(i),
            _ => None,
        }
    }
    fn real(&self, v: Value) -> Value {
        self.f.dfg.resolve_aliases(v)
    }
    fn args(&self, i: Inst) -> Vec<Value> {
        self.f.dfg.inst_args(i).iter().map(|v| self.real(*v)).collect()
    }
    /// The number, if it is written in the code
    fn number(&self, v: Value) -> Option<i64> {
        match self.f.dfg.insts[self.inst(self.real(v))?] {
            InstructionData::UnaryImm { opcode: Opcode::Iconst, imm } => Some(imm.bits()),
            _ => None,
        }
    }

    /// Finds the instructions that can wait until their answer is needed: it is used once, in the same block, and nothing that could
    /// change it happens in between
    fn plan(&mut self) {
        let d = &self.f.dfg;
        let blocks: Vec<Block> = self.tree.cfg_rpo().copied().collect();
        for b in &blocks {
            for i in self.f.layout.block_insts(*b) {
                for v in d.inst_values(i) {
                    let v = self.real(v).as_u32() as usize;
                    self.uses[v] += 1;
                }
            }
        }
        for b in &blocks {
            let all: Vec<Inst> = self.f.layout.block_insts(*b).collect();
            let mut user: HashMap<Value, usize> = HashMap::new();
            let (mut before, mut n) = (Vec::new(), 0);
            for (k, i) in all.iter().enumerate() {
                d.inst_values(*i).for_each(|v| { user.insert(self.real(v), k); });
                before.push(n);
                n += u32::from(acts(d.insts[*i].opcode()));
            }
            let mut at: Vec<usize> = (0..all.len()).collect();
            for (k, i) in all.iter().enumerate().rev() {
                let o = d.insts[*i].opcode();
                let [r] = d.inst_results(*i) else { continue };
                if acts(o) || self.uses[r.as_u32() as usize] != 1 {
                    continue;
                }
                let Some(u) = user.get(r) else { continue };
                if o != Opcode::Load || before[k] == before[at[*u]] {
                    at[k] = at[*u];
                    self.late[i.as_u32() as usize] = true;
                }
            }
        }
    }

    fn block(&mut self, b: Block) -> Result<(), String> {
        let head = self.heads.contains(&b);
        if head {
            self.put(I::Loop(BlockType::Empty));
            self.around.push(Around::Loop(b));
        }
        let mut after: Vec<Block> = self.tree.children(b).filter(|c| self.merge.contains(c)).collect();
        after.sort_by_key(|c| self.order[c]);
        for c in after.iter().rev() {
            self.put(I::Block(BlockType::Empty));
            self.around.push(Around::Before(*c));
        }
        self.inside(b)?;
        for c in after {
            self.around.pop();
            self.put(I::End);
            self.block(c)?;
        }
        if head {
            self.around.pop();
            self.put(I::End);
        }
        Ok(())
    }
    fn inside(&mut self, b: Block) -> Result<(), String> {
        let f = self.f;
        for i in f.layout.block_insts(b) {
            let data = &f.dfg.insts[i];
            let o = data.opcode();
            if self.late[i.as_u32() as usize] || constant(o) {
                continue;
            }
            match data {
                InstructionData::Jump { destination, .. } => self.jump(b, destination)?,
                InstructionData::Brif { arg, blocks, .. } => {
                    self.value(*arg);
                    if f.dfg.value_type(*arg) == types::I64 {
                        self.put(I::I64Const(0)).put(I::I64Ne);
                    }
                    self.put(I::If(BlockType::Empty));
                    self.around.push(Around::If);
                    self.jump(b, &blocks[0])?;
                    self.around.pop();
                    self.put(I::End);
                    self.jump(b, &blocks[1])?;
                }
                InstructionData::Trap { .. } => { self.put(I::Unreachable); }
                _ if o == Opcode::Return => {
                    self.args(i).into_iter().for_each(|v| self.value(v));
                    if self.frame > 0 {
                        let (frame, base) = (self.frame as i32, self.base);
                        self.put(I::LocalGet(base)).put(I::I32Const(frame)).put(I::I32Add).put(I::GlobalSet(0));
                    }
                    self.put(I::Return);
                }
                _ => {
                    let r = f.dfg.inst_results(i).first().copied();
                    let used = r.is_some_and(|r| self.uses[r.as_u32() as usize] > 0);
                    if used || acts(o) {
                        self.make(i)?;
                        if let Some(r) = r {
                            if used {
                                let n = self.name(r);
                                self.put(I::LocalSet(n));
                            } else {
                                self.put(I::Drop);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn jump(&mut self, from: Block, c: &ir::BlockCall) -> Result<(), String> {
        let d = &self.f.dfg;
        let to = c.block(&d.value_lists);
        let mut set = Vec::new();
        for (p, a) in d.block_params(to).iter().zip(c.args(&d.value_lists)) {
            let a = self.real(a.as_value().ok_or("a jump with an exception")?);
            if a != *p && self.uses[p.as_u32() as usize] > 0 {
                self.value(a);
                set.push(self.name(*p));
            }
        }
        // all are read before the first is changed
        set.into_iter().rev().for_each(|n| { self.put(I::LocalSet(n)); });
        let back = self.order[&to] <= self.order[&from];
        if !back && !self.merge.contains(&to) {
            return self.block(to);
        }
        let want = if back { Around::Loop(to) } else { Around::Before(to) };
        let n = self.around.iter().rev().position(|a| *a == want).ok_or("a jump out of order")?;
        self.put(I::Br(n as u32));
        Ok(())
    }

    /// Puts a value on the stack
    fn value(&mut self, v: Value) {
        let v = self.real(v);
        if let Some(i) = self.inst(v) {
            if self.late[i.as_u32() as usize] || constant(self.f.dfg.insts[i].opcode()) {
                return self.make(i).expect("only plain instructions wait");
            }
        }
        let n = self.name(v);
        self.put(I::LocalGet(n));
    }
    /// The lowest 32 bits of a value of 64
    fn low(&mut self, v: Value) {
        let v = self.real(v);
        if self.f.dfg.value_type(v) != types::I64 {
            return self.value(v);
        }
        let Some(i) = self.inst(v).filter(|i| self.late[i.as_u32() as usize] || constant(self.f.dfg.insts[*i].opcode())) else {
            self.value(v);
            self.put(I::I32WrapI64);
            return;
        };
        let a = self.args(i);
        match self.f.dfg.insts[i] {
            InstructionData::UnaryImm { opcode: Opcode::Iconst, imm } => { self.put(I::I32Const(imm.bits() as i32)); }
            InstructionData::StackAddr { stack_slot, offset, .. } => {
                let at = self.slots[stack_slot.as_u32() as usize] as i32 + i32::from(offset);
                self.put(I::LocalGet(self.base)).put(I::I32Const(at)).put(I::I32Add);
            }
            InstructionData::Binary { opcode: o @ (Opcode::Iadd | Opcode::Isub | Opcode::Imul), .. } => {
                self.low(a[0]);
                self.low(a[1]);
                self.put(match o { Opcode::Iadd => I::I32Add, Opcode::Isub => I::I32Sub, _ => I::I32Mul });
            }
            InstructionData::Unary { opcode: Opcode::Uextend, .. } => self.value(a[0]),
            _ => {
                self.value(v);
                self.put(I::I32WrapI64);
            }
        }
    }
    /// Puts a place on the stack and gives what is still to be added to it
    fn place(&mut self, v: Value, more: i32) -> MemArg {
        let v = self.real(v);
        let mut at = (v, i64::from(more));
        if let Some(i) = self.inst(v) {
            match self.f.dfg.insts[i] {
                InstructionData::StackAddr { stack_slot, offset, .. } => {
                    let o = self.slots[stack_slot.as_u32() as usize] as i32 + i32::from(offset) + more;
                    self.put(I::LocalGet(self.base));
                    return MemArg { offset: o as u64, align: 0, target: Default::default(), ordering: None };
                }
                InstructionData::Binary { opcode: Opcode::Iadd, args } if self.late[i.as_u32() as usize] => {
                    if let Some(n) = self.number(args[1]).filter(|n| (0..1 << 24).contains(n)) {
                        at = (args[0], at.1 + n);
                    }
                }
                _ => {}
            }
        }
        self.low(at.0);
        if at.1 < 0 {
            self.put(I::I32Const(at.1 as i32)).put(I::I32Add);
            at.1 = 0;
        }
        MemArg { offset: at.1 as u64, align: 0, target: Default::default(), ordering: None }
    }
    /// Cuts a number to its own width after counting with it
    fn cut(&mut self, t: types::Type) {
        if t == types::I8 || t == types::I16 {
            self.put(I::I32Const((1 << t.bits()) - 1)).put(I::I32And);
        }
    }
    /// Takes two values from the stack into locals
    fn two(&mut self, t: ValType) -> (u32, u32) {
        let (a, b) = (self.scratch(t), self.scratch(t));
        self.put(I::LocalSet(b)).put(I::LocalSet(a));
        (a, b)
    }
    fn call(&mut self, at: u32, takes: Vec<ValType>, gives: Vec<ValType>) {
        let k = self.kinds.of(takes, gives);
        self.put(I::I32Const(at as i32)).put(I::CallIndirect { type_index: k, table_index: 0 });
    }

    /// Writes one instruction. Its answer is on the stack afterwards
    fn make(&mut self, i: Inst) -> Result<(), String> {
        let f = self.f;
        let d = &f.dfg;
        let a = self.args(i);
        let o = d.insts[i].opcode();
        let t = d.inst_results(i).first().map_or(types::INVALID, |r| d.value_type(*r));
        let of = a.first().map_or(t, |a| d.value_type(*a));
        let wide = of == types::I64;
        let double = of == types::F64;
        macro_rules! either {
            ($wide:expr, $a:ident, $b:ident) => { if $wide { I::$a } else { I::$b } };
        }
        match d.insts[i] {
            InstructionData::UnaryImm { imm, .. } => {
                if t == types::I64 { self.put(I::I64Const(imm.bits())) } else { self.put(I::I32Const(imm.bits() as i32)) };
                self.cut(t);
            }
            InstructionData::UnaryIeee32 { imm, .. } => { self.put(I::F32Const(imm.as_f32().into())); }
            InstructionData::UnaryIeee64 { imm, .. } => { self.put(I::F64Const(imm.as_f64().into())); }
            InstructionData::StackAddr { .. } => {
                self.low(d.first_result(i));
                self.put(I::I64ExtendI32U);
            }
            InstructionData::FuncAddr { func_ref, .. } => {
                let at = self.slot(func_ref)?;
                self.put(I::I64Const(i64::from(at)));
            }
            InstructionData::Load { arg, offset, .. } => {
                let m = self.place(arg, offset.into());
                self.put(match t {
                    types::I8 => I::I32Load8U(m),
                    types::I16 => I::I32Load16U(m),
                    types::I32 => I::I32Load(m),
                    types::I64 => I::I64Load(m),
                    types::F32 => I::F32Load(m),
                    _ => I::F64Load(m),
                });
            }
            InstructionData::Store { offset, .. } => {
                let m = self.place(a[1], offset.into());
                self.value(a[0]);
                self.put(match of {
                    types::I8 => I::I32Store8(m),
                    types::I16 => I::I32Store16(m),
                    types::I32 => I::I32Store(m),
                    types::I64 => I::I64Store(m),
                    types::F32 => I::F32Store(m),
                    _ => I::F64Store(m),
                });
            }
            InstructionData::Call { func_ref, .. } => {
                a.iter().for_each(|v| self.value(*v));
                let at = self.slot(func_ref)?;
                if at >= self.first && at < self.first + self.count {
                    self.put(I::Call(at - self.first));
                } else {
                    let s = &d.signatures[d.ext_funcs[func_ref].signature];
                    self.call(at, s.params.iter().map(|p| val(p.value_type)).collect(), s.returns.iter().map(|p| val(p.value_type)).collect());
                }
            }
            InstructionData::CallIndirect { .. } => {
                let at = self.number(a[0]).ok_or("a call to an unknown place")? as u32;
                let k = self.m.known.get(&at).cloned().ok_or("a part of the runtime that is not known in a page")?;
                for (v, t) in a[1..].iter().zip(&k.takes) {
                    if *t == ValType::I32 { self.low(*v) } else { self.value(*v) }
                }
                self.call(k.at, k.takes, k.gives.into_iter().collect());
                if t == types::I64 && k.gives == Some(ValType::I32) {
                    self.put(I::I64ExtendI32U);
                }
            }
            InstructionData::IntCompare { cond, .. } => {
                for v in &a {
                    self.value(*v);
                    if cond != cond.unsigned() {
                        match of { types::I8 => { self.put(I::I32Extend8S); } types::I16 => { self.put(I::I32Extend16S); } _ => {} }
                    }
                }
                self.put(match cond {
                    IntCC::Equal => either!(wide, I64Eq, I32Eq),
                    IntCC::NotEqual => either!(wide, I64Ne, I32Ne),
                    IntCC::SignedLessThan => either!(wide, I64LtS, I32LtS),
                    IntCC::SignedLessThanOrEqual => either!(wide, I64LeS, I32LeS),
                    IntCC::SignedGreaterThan => either!(wide, I64GtS, I32GtS),
                    IntCC::SignedGreaterThanOrEqual => either!(wide, I64GeS, I32GeS),
                    IntCC::UnsignedLessThan => either!(wide, I64LtU, I32LtU),
                    IntCC::UnsignedLessThanOrEqual => either!(wide, I64LeU, I32LeU),
                    IntCC::UnsignedGreaterThan => either!(wide, I64GtU, I32GtU),
                    IntCC::UnsignedGreaterThanOrEqual => either!(wide, I64GeU, I32GeU),
                });
            }
            InstructionData::FloatCompare { cond, .. } => {
                a.iter().for_each(|v| self.value(*v));
                let c = match cond {
                    FloatCC::Equal => either!(double, F64Eq, F32Eq),
                    FloatCC::NotEqual => either!(double, F64Ne, F32Ne),
                    FloatCC::LessThan => either!(double, F64Lt, F32Lt),
                    FloatCC::LessThanOrEqual => either!(double, F64Le, F32Le),
                    FloatCC::GreaterThan => either!(double, F64Gt, F32Gt),
                    FloatCC::GreaterThanOrEqual => either!(double, F64Ge, F32Ge),
                    FloatCC::Unordered => {
                        let (x, y) = self.two(val(of));
                        let ne = || either!(double, F64Ne, F32Ne);
                        self.put(I::LocalGet(x)).put(I::LocalGet(x)).put(ne()).put(I::LocalGet(y)).put(I::LocalGet(y)).put(ne()).put(I::I32Or);
                        return Ok(());
                    }
                    c => return Err(format!("comparing with {c}")),
                };
                self.put(c);
            }
            InstructionData::Ternary { opcode: Opcode::Select, .. } => {
                self.value(a[1]);
                self.value(a[2]);
                self.value(a[0]);
                if wide {
                    self.put(I::I64Const(0)).put(I::I64Ne);
                }
                self.put(I::Select);
            }
            _ => self.count_with(o, &a, t, of)?,
        }
        Ok(())
    }
    fn slot(&self, r: FuncRef) -> Result<u32, String> {
        let ExternalName::User(u) = self.f.dfg.ext_funcs[r].name else { return Err("a function without a number".into()) };
        match self.m.slots[self.f.params.user_named_funcs()[u].index as usize] {
            0 => Err("a function that was not made".into()),
            n => Ok(n),
        }
    }
    fn count_with(&mut self, o: Opcode, a: &[Value], t: types::Type, of: types::Type) -> Result<(), String> {
        let wide = of == types::I64;
        let double = of == types::F64;
        let v = val(of);
        macro_rules! either {
            ($a:ident, $b:ident) => { if wide { I::$a } else { I::$b } };
        }
        macro_rules! float {
            ($a:ident, $b:ident) => { if double { I::$a } else { I::$b } };
        }
        macro_rules! zero {
            () => { if wide { I::I64Const(0) } else { I::I32Const(0) } };
        }
        // these need more than their arguments in order
        match o {
            Opcode::Ineg => {
                self.put(zero!());
                self.value(a[0]);
                self.put(either!(I64Sub, I32Sub));
                self.cut(of);
                return Ok(());
            }
            Opcode::Ishl | Opcode::Ushr => {
                self.value(a[0]);
                if wide {
                    self.value(a[1]);
                    if self.f.dfg.value_type(a[1]) != types::I64 {
                        self.put(I::I64ExtendI32U);
                    }
                } else {
                    self.low(a[1]);
                    if of != types::I32 {
                        self.put(I::I32Const(of.bits() as i32 - 1)).put(I::I32And);
                    }
                }
                self.put(if o == Opcode::Ishl { either!(I64Shl, I32Shl) } else { either!(I64ShrU, I32ShrU) });
                self.cut(of);
                return Ok(());
            }
            Opcode::Ireduce => {
                self.low(a[0]);
                self.cut(t);
                return Ok(());
            }
            _ => {}
        }
        a.iter().for_each(|x| self.value(*x));
        match o {
            Opcode::Iadd => { self.put(either!(I64Add, I32Add)); self.cut(of); }
            Opcode::Isub => { self.put(either!(I64Sub, I32Sub)); self.cut(of); }
            Opcode::Imul => { self.put(either!(I64Mul, I32Mul)); self.cut(of); }
            Opcode::Sdiv if of.bits() >= 32 => { self.put(either!(I64DivS, I32DivS)); }
            Opcode::Srem if of.bits() >= 32 => { self.put(either!(I64RemS, I32RemS)); }
            Opcode::Band => { self.put(either!(I64And, I32And)); }
            Opcode::Bor => { self.put(either!(I64Or, I32Or)); }
            Opcode::Bxor => { self.put(either!(I64Xor, I32Xor)); }
            Opcode::Ctz if of.bits() >= 32 => { self.put(either!(I64Ctz, I32Ctz)); }
            Opcode::Bitrev if wide => {
                let k = self.m.bitrev.clone();
                self.call(k.at, k.takes, k.gives.into_iter().collect());
            }
            Opcode::Smin | Opcode::Smax | Opcode::Umin | Opcode::Umax if of.bits() >= 32 || matches!(o, Opcode::Umin | Opcode::Umax) => {
                let (x, y) = self.two(v);
                self.put(I::LocalGet(x)).put(I::LocalGet(y)).put(I::LocalGet(x)).put(I::LocalGet(y));
                self.put(match o {
                    Opcode::Smin => either!(I64LtS, I32LtS),
                    Opcode::Smax => either!(I64GtS, I32GtS),
                    Opcode::Umin => either!(I64LtU, I32LtU),
                    _ => either!(I64GtU, I32GtU),
                });
                self.put(I::Select);
            }
            Opcode::Iabs if of.bits() >= 32 => {
                let x = self.scratch(v);
                self.put(I::LocalSet(x)).put(zero!()).put(I::LocalGet(x)).put(either!(I64Sub, I32Sub)).put(I::LocalGet(x));
                self.put(I::LocalGet(x)).put(zero!()).put(either!(I64LtS, I32LtS)).put(I::Select);
            }
            Opcode::Uextend => if t == types::I64 { self.put(I::I64ExtendI32U); },
            Opcode::Sextend => {
                match of { types::I8 => { self.put(I::I32Extend8S); } types::I16 => { self.put(I::I32Extend16S); } _ => {} }
                if t == types::I64 { self.put(I::I64ExtendI32S); } else { self.cut(t); }
            }
            Opcode::Bitcast => match (of, t) {
                (types::I32, types::F32) => { self.put(I::F32ReinterpretI32); }
                (types::F32, types::I32) => { self.put(I::I32ReinterpretF32); }
                (types::I64, types::F64) => { self.put(I::F64ReinterpretI64); }
                (types::F64, types::I64) => { self.put(I::I64ReinterpretF64); }
                _ => return Err(format!("{o} from {of} to {t}")),
            },
            Opcode::FcvtToSintSat if t == types::I64 => { self.put(float!(I64TruncSatF64S, I64TruncSatF32S)); }
            Opcode::FcvtFromSint if of.bits() >= 32 => {
                self.put(if t == types::F64 { either!(F64ConvertI64S, F64ConvertI32S) } else { either!(F32ConvertI64S, F32ConvertI32S) });
            }
            Opcode::Fpromote => { self.put(I::F64PromoteF32); }
            Opcode::Fdemote => { self.put(I::F32DemoteF64); }
            Opcode::Fadd => { self.put(float!(F64Add, F32Add)); }
            Opcode::Fsub => { self.put(float!(F64Sub, F32Sub)); }
            Opcode::Fmul => { self.put(float!(F64Mul, F32Mul)); }
            Opcode::Fdiv => { self.put(float!(F64Div, F32Div)); }
            Opcode::Fneg => { self.put(float!(F64Neg, F32Neg)); }
            Opcode::Fabs => { self.put(float!(F64Abs, F32Abs)); }
            Opcode::Floor => { self.put(float!(F64Floor, F32Floor)); }
            Opcode::Ceil => { self.put(float!(F64Ceil, F32Ceil)); }
            Opcode::Trunc => { self.put(float!(F64Trunc, F32Trunc)); }
            Opcode::Sqrt => { self.put(float!(F64Sqrt, F32Sqrt)); }
            Opcode::Fcopysign => { self.put(float!(F64Copysign, F32Copysign)); }
            _ => return Err(format!("{o} on {of} is not known in a page")),
        }
        Ok(())
    }
}
