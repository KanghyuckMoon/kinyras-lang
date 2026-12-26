//! Turns the typed tree straight into machine code. Multiplications and additions are never fused, so answers match Rust to the bit.
use crate::Fail;
use crate::check::Program;
use crate::rt;
use crate::syntax::{Op, Pos};
use crate::tir::{E, Func, Id, K, Math, S, Type};
use cranelift::codegen::ir::{BlockArg, FuncRef, MemFlagsData, SigRef, StackSlot};
use cranelift::prelude::{AbiParam, Block, Configurable, FloatCC, FunctionBuilder, FunctionBuilderContext, InstBuilder, IntCC, Signature, StackSlotData, StackSlotKind, TrapCode, Variable, settings, types};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A place where a run can stop.
#[derive(Clone, Debug)]
pub struct Site {
    pub pos: Pos,
    pub why: Why,
}
#[derive(Clone, Debug)]
pub enum Why {
    Index,
    Slice,
    Empty,
    Zero,
    Must(Vec<(String, Type)>, Option<String>),
}

/// Machine code. The first call compiles that value and the ones it calls directly. Code is never freed once made: a parked thread may still be inside it.
pub struct Image {
    /// For each value, a door that takes `(place for the result, places of the arguments)`. 0 means not made yet
    doors: Vec<AtomicUsize>,
    work: Mutex<Work>,
    pub bytes: AtomicUsize,
    /// Time spent compiling, in us
    pub took: AtomicUsize,
}
struct Work {
    m: JITModule,
    s: Shared<'static>,
    done: Vec<bool>,
}
// every pointer inside points to memory owned by `Work`, and only the thread holding the lock touches it
unsafe impl Send for Work {}

type V = cranelift::prelude::Value;

struct Shared<'a> {
    p: &'a Program,
    ids: Vec<Option<FuncId>>,
    /// Values whose answers are kept in the store
    step: Vec<bool>,
    types: HashMap<Type, i64>,
}

/// How a value is held right now.
#[derive(Clone)]
enum Home {
    Regs(Vec<Variable>),
    Slot(StackSlot),
    Ptr(Variable),
}

enum Exit {
    Regs,
    Into(V, i32),
}

struct Gen<'a, 'b, 'c> {
    b: FunctionBuilder<'b>,
    m: &'a mut JITModule,
    s: &'a mut Shared<'c>,
    f: &'a Func,
    homes: Vec<Option<Home>>,
    loops: Vec<(Block, Block)>,
    labels: HashMap<usize, (Block, Exit, Type)>,
    refs: HashMap<usize, FuncRef>,
    sigs: HashMap<(Vec<types::Type>, Option<types::Type>), SigRef>,
    made: HashMap<usize, Variable>,
    ret: Option<V>,
}

const PTR: types::Type = types::I64;
const FL: MemFlagsData = MemFlagsData::trusted();

fn slots(t: &Type, out: &mut Vec<types::Type>) {
    match t {
        Type::Unit | Type::Never => {}
        Type::Bool => out.push(types::I8),
        Type::Int | Type::Str => out.push(types::I64),
        Type::F32 => out.push(types::F32),
        Type::F64 => out.push(types::F64),
        Type::V2 => out.extend([types::F32; 2]),
        Type::V3 => out.extend([types::F32; 3]),
        Type::Opt(t) => {
            out.push(types::I8);
            slots(t, out);
        }
        Type::Tuple(v) => v.iter().for_each(|t| slots(t, out)),
        Type::List(_) | Type::Shape(_) => unreachable!("lists and shapes live in memory"),
    }
}
fn slot_types(t: &Type) -> Vec<types::Type> {
    let mut v = Vec::new();
    slots(t, &mut v);
    v
}
fn width(t: types::Type) -> i32 {
    if t == types::I64 || t == types::F64 { 8 } else { 4 }
}

/// The signature of a value: the place for the result (none if it fits one register), then the arguments
fn signature(m: &JITModule, f: &Func) -> (Signature, bool) {
    let mut s = m.make_signature();
    let r = if f.ret.flat() { slot_types(&f.ret) } else { Vec::new() };
    let direct = f.ret.flat() && r.len() <= 1;
    if direct {
        s.returns.extend(r.into_iter().map(AbiParam::new));
    } else {
        s.params.push(AbiParam::new(PTR));
    }
    for (id, inout) in &f.params {
        let t = &f.locals[*id].ty;
        if *inout || !t.flat() {
            s.params.push(AbiParam::new(PTR));
        } else {
            s.params.extend(slot_types(t).into_iter().map(AbiParam::new));
        }
    }
    (s, direct)
}

/// `step` marks the values that are called through the store
pub fn build(p: &'static Program, step: Vec<bool>) -> Image {
    let mut flags = settings::builder();
    for (k, v) in [("opt_level", "speed"), ("is_pic", "false"), ("use_colocated_libcalls", "false"), ("enable_verifier", if cfg!(debug_assertions) { "true" } else { "false" })] {
        flags.set(k, v).unwrap();
    }
    let isa = cranelift_native::builder().unwrap().finish(settings::Flags::new(flags)).unwrap();
    let mut m = JITModule::new(JITBuilder::with_isa(isa, cranelift_module::default_libcall_names()));
    let ids = p.funcs.iter().enumerate().map(|(k, f)| f.body.as_ref().map(|_| m.declare_function(&format!("f{k}"), Linkage::Local, &signature(&m, f).0).unwrap())).collect();
    let n = p.funcs.len();
    Image { doors: (0..n).map(|_| AtomicUsize::new(0)).collect(), work: Mutex::new(Work { m, s: Shared { p, ids, step, types: HashMap::new() }, done: vec![false; n] }), bytes: AtomicUsize::new(0), took: AtomicUsize::new(0) }
}

impl Image {
    /// The door of a value. 0 for an outside value
    pub fn door(&self, k: usize) -> Result<usize, Fail> {
        match self.doors[k].load(Ordering::Acquire) {
            0 => self.make(&[k]).map(|()| self.doors[k].load(Ordering::Acquire)),
            d => Ok(d),
        }
    }
    /// Compiles these values and the ones they call directly
    pub fn make(&self, want: &[usize]) -> Result<(), Fail> {
        let mut g = self.work.lock().unwrap();
        let t = std::time::Instant::now();
        let Work { m, s, done } = &mut *g;
        let p = s.p;
        let mut ctx = m.make_context();
        let mut fx = FunctionBuilderContext::new();
        let mut todo = want.to_vec();
        while let Some(k) = todo.pop() {
            let (Some(id), Some(body), false) = (s.ids[k], &p.funcs[k].body, done[k]) else { continue };
            done[k] = true;
            crate::check::each(body, &mut |e| if let K::Call(c, v) = &e.k { if !v.is_empty() && !s.step[*c] { todo.push(*c) } });
            let f = &p.funcs[k];
            ctx.func.signature = signature(m, f).0;
            function(FunctionBuilder::new(&mut ctx.func, &mut fx), m, s, f, body);
            m.define_function(id, &mut ctx).map_err(|e| Fail::new(f.pos, "K099", format!("`{}` could not be compiled", f.name), format!("{e:?}"), "this is a bug in Kinyras. Please report it with this source"))?;
            self.bytes.fetch_add(ctx.compiled_code().map_or(0, |c| c.code_buffer().len()), Ordering::Relaxed);
            m.clear_context(&mut ctx);
        }
        let mut doors = Vec::new();
        for &k in want {
            if let (Some(id), 0) = (s.ids[k], self.doors[k].load(Ordering::Relaxed)) {
                doors.push((k, door(m, &mut ctx, &mut fx, k, &p.funcs[k], id)));
            }
        }
        m.finalize_definitions().unwrap();
        for (k, d) in doors {
            self.doors[k].store(m.get_finalized_function(d) as usize, Ordering::Release);
        }
        self.took.fetch_add(t.elapsed().as_micros() as usize, Ordering::Relaxed);
        Ok(())
    }
}

/// The door used to call from outside
fn door(m: &mut JITModule, ctx: &mut cranelift::codegen::Context, fx: &mut FunctionBuilderContext, k: usize, f: &Func, id: FuncId) -> FuncId {
    let mut sig = m.make_signature();
    sig.params.extend([AbiParam::new(PTR); 2]);
    let door = m.declare_function(&format!("d{k}"), Linkage::Local, &sig).unwrap();
    ctx.func.signature = sig;
    let mut b = FunctionBuilder::new(&mut ctx.func, fx);
    let e = b.create_block();
    b.append_block_params_for_function_params(e);
    b.switch_to_block(e);
    b.seal_block(e);
    let (out, args) = (b.block_params(e)[0], b.block_params(e)[1]);
    let direct = signature(m, f).1;
    let mut v = if direct { Vec::new() } else { vec![out] };
    for (i, (l, inout)) in f.params.iter().enumerate() {
        let q = b.ins().load(PTR, FL, args, 8 * i as i32);
        let t = &f.locals[*l].ty;
        if *inout || !t.flat() {
            v.push(q);
        } else {
            let mut at = 0;
            for t in slot_types(t) {
                v.push(b.ins().load(t, FL, q, at));
                at += width(t);
            }
        }
    }
    let r = m.declare_func_in_func(id, b.func);
    let c = b.ins().call(r, &v);
    if let (true, Some(x)) = (direct, b.inst_results(c).first().copied()) {
        let x = if b.func.dfg.value_type(x) == types::I8 { b.ins().uextend(types::I32, x) } else { x };
        b.ins().store(FL, x, out, 0);
    }
    b.ins().return_(&[]);
    b.finalize(m.target_config());
    m.define_function(door, ctx).unwrap();
    m.clear_context(ctx);
    door
}

fn function<'c>(b: FunctionBuilder, m: &mut JITModule, s: &mut Shared<'c>, f: &Func, body: &E) {
    let (_, direct) = signature(m, f);
    let mut g = Gen { b, m, s, f, homes: vec![None; f.locals.len()], loops: Vec::new(), labels: HashMap::new(), refs: HashMap::new(), sigs: HashMap::new(), made: HashMap::new(), ret: None };
    let e = g.b.create_block();
    g.b.append_block_params_for_function_params(e);
    g.b.switch_to_block(e);
    g.b.seal_block(e);
    let mut given = g.b.block_params(e).to_vec().into_iter();
    // the place of a value computed only once is filled when it is first read
    let mut zero = Vec::new();
    crate::check::each(body, &mut |x| if let K::Call(k, v) = &x.k { if v.is_empty() && x.place() && !zero.contains(k) { zero.push(*k) } });
    for k in zero {
        let v = g.b.declare_var(PTR);
        let n = g.b.ins().iconst(PTR, 0);
        g.b.def_var(v, n);
        g.made.insert(k, v);
    }
    if !direct {
        g.ret = given.next();
    }
    for (id, inout) in &f.params {
        let l = &f.locals[*id];
        if *inout || !l.ty.flat() {
            let v = g.b.declare_var(PTR);
            g.b.def_var(v, given.next().unwrap());
            g.homes[*id] = Some(Home::Ptr(v));
        } else {
            let n = slot_types(&l.ty).len();
            let v: Vec<V> = given.by_ref().take(n).collect();
            g.set_local(*id, v);
        }
    }
    g.finish(body);
    g.b.seal_all_blocks();
    let c = g.m.target_config();
    g.b.finalize(c);
}

impl Gen<'_, '_, '_> {
    fn size(&self, t: &Type) -> i32 {
        rt::size(t, &self.s.p.shapes) as i32
    }
    fn int(&mut self, x: i64) -> V {
        self.b.ins().iconst(types::I64, x)
    }
    fn temp(&mut self, n: i32) -> V {
        let s = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, n.max(8) as u32, 3));
        self.b.ins().stack_addr(PTR, s, 0)
    }
    fn block(&mut self, t: &[types::Type]) -> Block {
        let b = self.b.create_block();
        for t in t {
            self.b.append_block_param(b, *t);
        }
        b
    }
    fn go(&mut self, to: Block, v: &[V]) {
        let v: Vec<BlockArg> = v.iter().map(|v| (*v).into()).collect();
        self.b.ins().jump(to, &v);
    }
    /// Control never gets here. Whatever is written after this is thrown away
    fn dead(&mut self) {
        let b = self.b.create_block();
        self.b.switch_to_block(b);
    }
    fn trap(&mut self) {
        self.b.ins().trap(TrapCode::user(1).unwrap());
        self.dead();
    }
    fn rt(&mut self, f: *const u8, args: &[V], ret: Option<types::Type>) -> Option<V> {
        let t: Vec<types::Type> = args.iter().map(|a| self.b.func.dfg.value_type(*a)).collect();
        let key = (t, ret);
        let sig = match self.sigs.get(&key) {
            Some(s) => *s,
            None => {
                let mut s = self.m.make_signature();
                s.params.extend(key.0.iter().map(|t| AbiParam::new(*t)));
                s.returns.extend(ret.iter().map(|t| AbiParam::new(*t)));
                let r = self.b.import_signature(s);
                self.sigs.insert(key, r);
                r
            }
        };
        let f = self.b.ins().iconst(PTR, f as i64);
        let c = self.b.ins().call_indirect(sig, f, args);
        self.b.inst_results(c).first().copied()
    }
    fn site(&mut self, pos: Pos, why: Why) -> V {
        // read after a stop, so it is never freed, like the machine code
        let p: *const Site = Box::leak(Box::new(Site { pos, why }));
        self.int(p as i64)
    }
    /// If the condition fails, reports the place and two numbers and stops
    fn guard(&mut self, bad: V, pos: Pos, why: Why, a: V, b: V) {
        let (no, ok) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(no);
        self.b.ins().brif(bad, no, &[], ok, &[]);
        self.b.switch_to_block(no);
        let s = self.site(pos, why);
        self.rt(rt::fail as *const u8, &[s, a, b], None);
        self.b.ins().trap(TrapCode::user(1).unwrap());
        self.b.switch_to_block(ok);
    }
    fn type_id(&mut self, t: &Type) -> V {
        let i = *self.s.types.entry(t.clone()).or_insert_with(|| {
            let p: *const Type = Box::leak(Box::new(t.clone()));
            p as i64
        });
        self.int(i)
    }
    fn zeros(&mut self, t: &Type) -> Vec<V> {
        slot_types(t).into_iter().map(|t| if t == types::F32 { self.b.ins().f32const(0.0) } else if t == types::F64 { self.b.ins().f64const(0.0) } else { self.b.ins().iconst(t, 0) }).collect()
    }
    fn load(&mut self, t: &Type, p: V, at: i32) -> Vec<V> {
        let mut o = at;
        slot_types(t).into_iter().map(|t| {
            let v = self.b.ins().load(t, FL, p, o);
            o += width(t);
            v
        }).collect()
    }
    fn store(&mut self, v: &[V], p: V, at: i32) {
        let mut o = at;
        for x in v {
            let t = self.b.func.dfg.value_type(*x);
            let x = if t == types::I8 { self.b.ins().uextend(types::I32, *x) } else { *x };
            self.b.ins().store(FL, x, p, o);
            o += width(t);
        }
    }
    fn plus(&mut self, p: V, o: i32) -> V {
        if o == 0 { p } else { self.b.ins().iadd_imm_s(p, i64::from(o)) }
    }
    /// Moves bytes as they are
    fn bytes(&mut self, to: V, o: i32, from: V, fo: i32, n: i32) {
        if n <= 96 {
            let mut k = 0;
            let mut got = Vec::new();
            while k < n {
                let t = if n - k >= 8 { types::I64 } else { types::I32 };
                got.push((self.b.ins().load(t, FL, from, fo + k), k));
                k += width(t);
            }
            for (v, k) in got {
                self.b.ins().store(FL, v, to, o + k);
            }
        } else {
            let (a, b, n) = (self.plus(to, o), self.plus(from, fo), self.int(i64::from(n)));
            self.rt(rt::copy_bytes as *const u8, &[a, b, n], None);
        }
    }
    fn home(&mut self, id: Id) -> Home {
        if let Some(h) = &self.homes[id] {
            return h.clone();
        }
        let l = &self.f.locals[id];
        let h = if l.alias.is_some() {
            Home::Ptr(self.b.declare_var(PTR))
        } else if l.ty.flat() && !l.addressed {
            Home::Regs(slot_types(&l.ty).into_iter().map(|t| self.b.declare_var(t)).collect())
        } else {
            let n = self.size(&l.ty).max(8) as u32;
            Home::Slot(self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, n, 3)))
        };
        self.homes[id] = Some(h.clone());
        h
    }
    fn set_local(&mut self, id: Id, v: Vec<V>) {
        match self.home(id) {
            Home::Regs(r) => r.iter().zip(v).for_each(|(r, v)| self.b.def_var(*r, v)),
            Home::Slot(s) => {
                let p = self.b.ins().stack_addr(PTR, s, 0);
                self.store(&v, p, 0);
            }
            Home::Ptr(p) => {
                let p = self.b.use_var(p);
                self.store(&v, p, 0);
            }
        }
    }
    /// Whether the value of this expression is in memory
    fn in_mem(&mut self, e: &E) -> bool {
        if !e.ty.flat() {
            return true;
        }
        match &e.k {
            K::Local(i) => !matches!(self.home(*i), Home::Regs(_)),
            K::Field(a, _) | K::Comp(a, _) | K::Unwrap(a, _) | K::CompAt(a, ..) => self.in_mem(a),
            K::At(..) => true,
            K::Call(k, _) => self.made.contains_key(k) && e.place(),
            _ => false,
        }
    }
    fn offset(&self, t: &Type, k: usize) -> i32 {
        match t {
            Type::Shape(i) => self.s.p.shapes[*i].fields[..k].iter().map(|f| self.size(&f.1)).sum(),
            Type::Tuple(v) => v[..k].iter().map(|t| self.size(t)).sum(),
            _ => 4 * k as i32,
        }
    }
    /// Where the value is. A value without a place is made in a temporary one
    fn addr(&mut self, e: &E) -> (V, i32) {
        if self.in_mem(e) {
            match &e.k {
                K::Local(i) => {
                    return match self.home(*i) {
                        Home::Ptr(v) => (self.b.use_var(v), 0),
                        Home::Slot(s) => (self.b.ins().stack_addr(PTR, s, 0), 0),
                        Home::Regs(_) => unreachable!(),
                    };
                }
                K::Field(a, k) | K::Comp(a, k) => {
                    let (p, o) = self.addr(a);
                    return (p, o + self.offset(&a.ty, *k));
                }
                K::CompAt(a, i, pos) => {
                    let i = self.val(i)[0];
                    let (p, o) = self.addr(a);
                    let n = self.int(a.ty.parts() as i64);
                    let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i, n);
                    self.guard(bad, *pos, Why::Index, i, n);
                    let x = self.b.ins().imul_imm_s(i, 4);
                    return (self.b.ins().iadd(p, x), o);
                }
                K::At(a, i, pos) => {
                    let i = self.val(i)[0];
                    let (p, o) = self.addr(a);
                    let d = self.b.ins().load(PTR, FL, p, o);
                    let n = self.b.ins().load(types::I64, FL, p, o + 8);
                    let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i, n);
                    self.guard(bad, *pos, Why::Index, i, n);
                    let s = i64::from(self.size(&e.ty));
                    let x = self.b.ins().imul_imm_s(i, s);
                    return (self.b.ins().iadd(d, x), 0);
                }
                K::Unwrap(a, pos) => {
                    let (p, o) = self.addr(a);
                    let on = self.b.ins().load(types::I8, FL, p, o);
                    let bad = self.b.ins().icmp_imm_s(IntCC::Equal, on, 0);
                    let z = self.int(0);
                    self.guard(bad, *pos, Why::Empty, z, z);
                    return (p, o + 4);
                }
                K::Call(k, _) if e.place() => return (self.made(*k), 0),
                _ => {}
            }
        }
        let n = self.size(&e.ty);
        let t = self.temp(n);
        if let K::Slice(..) = e.k { self.view(e, t, 0) } else { self.into(e, t, 0) }
        (t, 0)
    }
    fn made(&mut self, k: usize) -> V {
        let v = self.made[&k];
        let p = self.b.use_var(v);
        let (get, ok) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(get);
        self.b.ins().brif(p, ok, &[], get, &[]);
        self.b.switch_to_block(get);
        let n = self.int(k as i64);
        let p = self.rt(rt::made as *const u8, &[n], Some(PTR)).unwrap();
        self.b.def_var(v, p);
        self.b.ins().jump(ok, &[]);
        self.b.switch_to_block(ok);
        self.b.use_var(v)
    }
    fn run(&mut self, e: &E) {
        match &e.k {
            K::Block(None, v, None) => v.iter().for_each(|s| self.stmt(s)),
            _ if matches!(e.ty, Type::Unit | Type::Never) || e.ty.flat() => {
                self.val(e);
            }
            _ => {
                self.addr(e);
            }
        }
    }
    fn stmts(&mut self, v: &[S]) {
        v.iter().for_each(|s| self.stmt(s));
    }
    /// Gives the value at the end of the function and returns
    fn finish(&mut self, e: &E) {
        if e.ty == Type::Never || self.f.ret == Type::Unit {
            self.run(e);
            if self.f.ret == Type::Unit {
                self.b.ins().return_(&[]);
            } else {
                self.b.ins().trap(TrapCode::user(1).unwrap());
            }
            return;
        }
        self.give(Some(e));
    }
    fn give(&mut self, e: Option<&E>) {
        match (self.ret, e) {
            (Some(p), Some(e)) => {
                self.into(e, p, 0);
                self.b.ins().return_(&[]);
            }
            (_, Some(e)) => {
                let v = self.val(e);
                self.b.ins().return_(&v);
            }
            _ => {
                self.b.ins().return_(&[]);
            }
        }
    }
    fn stmt(&mut self, s: &S) {
        match s {
            S::Let(id, e) => match self.home(*id) {
                Home::Ptr(v) => {
                    let (p, o) = self.addr(e);
                    let p = self.plus(p, o);
                    self.b.def_var(v, p);
                }
                Home::Regs(_) => {
                    let v = self.val(e);
                    self.set_local(*id, v);
                }
                Home::Slot(s) => {
                    let p = self.b.ins().stack_addr(PTR, s, 0);
                    self.into(e, p, 0);
                }
            },
            S::Set(to, e) => {
                if e.ty.flat() {
                    let v = self.val(e);
                    self.set(to, v);
                } else {
                    // the right side may read the left side, so it is moved only when complete
                    let n = self.size(&e.ty);
                    let t = self.temp(n);
                    self.into(e, t, 0);
                    let (p, o) = self.addr(to);
                    self.bytes(p, o, t, 0, n);
                }
            }
            S::Range(id, a, b, body) => {
                let a = self.val(a)[0];
                let b = self.val(b)[0];
                self.set_local(*id, vec![a]);
                let (head, go, next, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                let Home::Regs(r) = self.home(*id) else { unreachable!() };
                let i = self.b.use_var(r[0]);
                let c = self.b.ins().icmp(IntCC::SignedLessThan, i, b);
                self.b.ins().brif(c, go, &[], out, &[]);
                self.b.switch_to_block(go);
                self.loops.push((out, next));
                self.stmts(body);
                self.loops.pop();
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(next);
                let i = self.b.use_var(r[0]);
                let i = self.b.ins().iadd_imm_s(i, 1);
                self.b.def_var(r[0], i);
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(out);
            }
            S::While(c, body) => {
                let (head, go, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                let c = self.val(c)[0];
                self.b.ins().brif(c, go, &[], out, &[]);
                self.b.switch_to_block(go);
                self.loops.push((out, head));
                self.stmts(body);
                self.loops.pop();
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(out);
            }
            S::Break => {
                let b = self.loops.last().unwrap().0;
                self.b.ins().jump(b, &[]);
                self.dead();
            }
            S::Continue => {
                let b = self.loops.last().unwrap().1;
                self.b.ins().jump(b, &[]);
                self.dead();
            }
            S::Return(e) => {
                self.give(e.as_ref());
                self.dead();
            }
            S::Leave(l, e) => {
                let (to, into) = match &self.labels[l] {
                    (b, Exit::Regs, _) => (*b, None),
                    (b, Exit::Into(p, o), _) => (*b, Some((*p, *o))),
                };
                match (into, e) {
                    (Some((p, o)), Some(e)) => {
                        self.into(e, p, o);
                        self.go(to, &[]);
                    }
                    (_, Some(e)) => {
                        let v = self.val(e);
                        self.go(to, &v);
                    }
                    _ => self.go(to, &[]),
                }
                self.dead();
            }
            S::Expr(e) => self.run(e),
            S::Must(c, show, pos, say) => {
                let c = self.val(c)[0];
                let (no, ok) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(no);
                self.b.ins().brif(c, ok, &[], no, &[]);
                self.b.switch_to_block(no);
                let n: i32 = show.iter().map(|s| self.size(&s.1.ty)).sum();
                let p = self.temp(n);
                let mut o = 0;
                for (_, e) in show {
                    self.into(e, p, o);
                    o += self.size(&e.ty);
                }
                let s = self.site(*pos, Why::Must(show.iter().map(|s| (s.0.clone(), s.1.ty.clone())).collect(), say.clone()));
                let n = self.int(i64::from(n));
                self.rt(rt::must as *const u8, &[s, p, n], None);
                self.b.ins().trap(TrapCode::user(1).unwrap());
                self.b.switch_to_block(ok);
            }
        }
    }
    /// At which register a field of a spread value starts
    fn part(t: &Type, k: usize) -> (usize, usize) {
        match t {
            Type::Tuple(v) => (v[..k].iter().map(|t| slot_types(t).len()).sum(), slot_types(&v[k]).len()),
            _ => (k, 1),
        }
    }
    fn set(&mut self, to: &E, v: Vec<V>) {
        if self.in_mem(to) {
            let (p, o) = self.addr(to);
            self.store(&v, p, o);
            return;
        }
        match &to.k {
            K::Local(i) => self.set_local(*i, v),
            K::Field(a, k) | K::Comp(a, k) => {
                let mut all = self.val(a);
                let (s, n) = Self::part(&a.ty, *k);
                all.splice(s..s + n, v);
                self.set(a, all);
            }
            K::CompAt(a, i, pos) => {
                let i = self.val(i)[0];
                let all = self.val(a);
                let n = self.int(all.len() as i64);
                let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i, n);
                self.guard(bad, *pos, Why::Index, i, n);
                let all = all.into_iter().enumerate().map(|(k, x)| {
                    let c = self.b.ins().icmp_imm_s(IntCC::Equal, i, k as i64);
                    self.b.ins().select(c, v[0], x)
                }).collect();
                self.set(a, all);
            }
            K::Unwrap(a, _) => {
                let mut all = self.val(a);
                all.splice(1.., v);
                self.set(a, all);
            }
            _ => unreachable!("a place to change starts from a name"),
        }
    }
    /// Refers to a slice of a list without copying it
    fn view(&mut self, e: &E, to: V, at: i32) {
        let K::Slice(a, i, j, pos) = &e.k else { unreachable!() };
        let Type::List(t) = &e.ty else { unreachable!() };
        let (p, o) = self.addr(a);
        let d = self.b.ins().load(PTR, FL, p, o);
        let n = self.b.ins().load(types::I64, FL, p, o + 8);
        let i = match i { Some(i) => self.val(i)[0], None => self.int(0) };
        let j = match j { Some(j) => self.val(j)[0], None => n };
        let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThan, j, n);
        self.guard(bad, *pos, Why::Slice, j, n);
        let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThan, i, j);
        self.guard(bad, *pos, Why::Slice, i, j);
        let s = i64::from(self.size(t));
        let x = self.b.ins().imul_imm_s(i, s);
        let d = self.b.ins().iadd(d, x);
        let n = self.b.ins().isub(j, i);
        for (k, v) in [d, n, n].into_iter().enumerate() {
            self.b.ins().store(FL, v, to, at + 8 * k as i32);
        }
    }
    fn deep(&mut self, t: &Type, from: V, fo: i32, to: V, o: i32) {
        if t.plain(&self.s.p.shapes) {
            let n = self.size(t);
            self.bytes(to, o, from, fo, n);
        } else {
            let (id, a, b) = (self.type_id(t), self.plus(from, fo), self.plus(to, o));
            self.rt(rt::deep_copy as *const u8, &[id, a, b], None);
        }
    }
    fn alloc(&mut self, n: V, stride: i32, to: V, o: i32) -> V {
        let b = self.b.ins().imul_imm_s(n, i64::from(stride));
        let p = self.rt(rt::alloc as *const u8, &[b], Some(PTR)).unwrap();
        for (k, v) in [p, n, n].into_iter().enumerate() {
            self.b.ins().store(FL, v, to, o + 8 * k as i32);
        }
        p
    }
    /// Makes the value in this place
    fn into(&mut self, e: &E, to: V, o: i32) {
        if e.ty == Type::Never {
            self.run(e);
            return self.trap();
        }
        if e.ty.flat() {
            let v = self.val(e);
            return self.store(&v, to, o);
        }
        match &e.k {
            K::Copy(a) => {
                let (p, fo) = self.addr(a);
                self.deep(&e.ty, p, fo, to, o);
            }
            K::Slice(..) => {
                let t = self.temp(rt::LIST as i32);
                self.view(e, t, 0);
                self.deep(&e.ty, t, 0, to, o);
            }
            K::Shape(v, _) | K::Tuple(v) => {
                for (k, x) in v.iter().enumerate() {
                    let at = o + self.offset(&e.ty, k);
                    self.into(x, to, at);
                }
            }
            K::None => {
                let z = self.b.ins().iconst(types::I32, 0);
                self.b.ins().store(FL, z, to, o);
            }
            K::Some(a) => {
                self.into(a, to, o + 4);
                let z = self.b.ins().iconst(types::I32, 1);
                self.b.ins().store(FL, z, to, o);
            }
            K::List(v) => {
                let Type::List(t) = &e.ty else { unreachable!() };
                if v.is_empty() {
                    let z = self.int(0);
                    for k in 0..3 {
                        self.b.ins().store(FL, z, to, o + 8 * k);
                    }
                    return;
                }
                let (n, s) = (self.int(v.len() as i64), self.size(t));
                let p = self.alloc(n, s, to, o);
                for (k, x) in v.iter().enumerate() {
                    self.into(x, p, s * k as i32);
                }
            }
            K::Fill(a, n) => {
                let s = self.size(&a.ty);
                let t = self.temp(s);
                self.into(a, t, 0);
                let n = self.val(n)[0];
                let p = self.alloc(n, s, to, o);
                let (head, go, out) = (self.block(&[types::I64]), self.b.create_block(), self.b.create_block());
                let z = self.int(0);
                self.go(head, &[z]);
                self.b.switch_to_block(head);
                let i = self.b.block_params(head)[0];
                let c = self.b.ins().icmp(IntCC::SignedLessThan, i, n);
                self.b.ins().brif(c, go, &[], out, &[]);
                self.b.switch_to_block(go);
                let x = self.b.ins().imul_imm_s(i, i64::from(s));
                let q = self.b.ins().iadd(p, x);
                self.deep(&a.ty, t, 0, q, 0);
                let i = self.b.ins().iadd_imm_s(i, 1);
                self.go(head, &[i]);
                self.b.switch_to_block(out);
            }
            K::If(c, a, b) => {
                let (y, n, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let c = self.val(c)[0];
                self.b.ins().brif(c, y, &[], n, &[]);
                for (at, e) in [(y, a), (n, b)] {
                    self.b.switch_to_block(at);
                    self.into(e, to, o);
                    self.b.ins().jump(out, &[]);
                }
                self.b.switch_to_block(out);
            }
            K::Block(l, v, last) => {
                let out = l.map(|l| {
                    let b = self.b.create_block();
                    self.labels.insert(l, (b, Exit::Into(to, o), e.ty.clone()));
                    b
                });
                self.stmts(v);
                match last {
                    Some(e) => self.into(e, to, o),
                    None => self.trap(),
                }
                if let Some(b) = out {
                    self.b.ins().jump(b, &[]);
                    self.b.switch_to_block(b);
                }
            }
            K::Call(k, v) if !e.place() => {
                let to = self.plus(to, o);
                self.call(*k, v, Some(to));
            }
            _ => {
                let n = self.size(&e.ty);
                let (p, fo) = self.addr(e);
                self.bytes(to, o, p, fo, n);
            }
        }
    }
    fn call(&mut self, k: usize, v: &[E], out: Option<V>) -> Vec<V> {
        let f = &self.s.p.funcs[k];
        let ret = f.ret.clone();
        let lent: Vec<Id> = v.iter().filter_map(|a| if let K::Mut(e) = &a.k { e.root() } else { None }).collect();
        // outside values and values that go through the store take every argument by place
        let step = self.s.step[k] && !v.is_empty();
        let outside = self.s.ids[k].is_none() || step;
        let mut args = Vec::new();
        for a in v {
            if let K::Mut(e) = &a.k {
                let (p, o) = self.addr(e);
                args.push(self.plus(p, o));
            } else if a.ty.flat() && !outside {
                args.extend(self.val(a));
            } else {
                let (p, o) = self.addr(a);
                let mut p = self.plus(p, o);
                if a.root().is_some_and(|r| lent.contains(&r)) {
                    let n = self.size(&a.ty);
                    let t = self.temp(n);
                    self.deep(&a.ty, p, 0, t, 0);
                    p = t;
                }
                args.push(p);
            }
        }
        if outside {
            let n = self.size(&ret);
            let out = out.unwrap_or_else(|| self.temp(n));
            let list = self.temp(8 * args.len() as i32);
            for (i, a) in args.iter().enumerate() {
                self.b.ins().store(FL, *a, list, 8 * i as i32);
            }
            let (k, n) = (self.int(k as i64), self.int(args.len() as i64));
            self.rt(if step { crate::memo::step as *const u8 } else { rt::call_outside as *const u8 }, &[k, list, n, out], None);
            return if ret.flat() { self.load(&ret, out, 0) } else { Vec::new() };
        }
        let direct = ret.flat() && slot_types(&ret).len() <= 1;
        let mut place = None;
        if !direct {
            let n = self.size(&ret);
            let p = out.unwrap_or_else(|| self.temp(n));
            args.insert(0, p);
            place = Some(p);
        }
        let r = match self.refs.get(&k) {
            Some(r) => *r,
            None => {
                let r = self.m.declare_func_in_func(self.s.ids[k].unwrap(), self.b.func);
                self.refs.insert(k, r);
                r
            }
        };
        let c = self.b.ins().call(r, &args);
        match place {
            None => self.b.inst_results(c).to_vec(),
            Some(p) if ret.flat() => self.load(&ret, p, 0),
            _ => Vec::new(),
        }
    }
    /// A value spread over registers
    fn val(&mut self, e: &E) -> Vec<V> {
        if e.ty.flat() && self.in_mem(e) {
            let (p, o) = self.addr(e);
            return self.load(&e.ty, p, o);
        }
        match &e.k {
            K::F(x) => vec![self.b.ins().f32const(*x)],
            K::D(x) => vec![self.b.ins().f64const(*x)],
            K::I(x) => vec![self.int(*x)],
            K::B(x) => vec![self.b.ins().iconst(types::I8, i64::from(*x))],
            K::S(x) => {
                let i = rt::word(x);
                vec![self.int(i)]
            }
            K::Local(i) => {
                let Home::Regs(r) = self.home(*i) else { unreachable!() };
                r.iter().map(|r| self.b.use_var(*r)).collect()
            }
            K::Field(a, k) | K::Comp(a, k) => {
                let v = self.val(a);
                let (s, n) = Self::part(&a.ty, *k);
                v[s..s + n].to_vec()
            }
            K::CompAt(a, i, pos) => {
                let i = self.val(i)[0];
                let v = self.val(a);
                let n = self.int(v.len() as i64);
                let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i, n);
                self.guard(bad, *pos, Why::Index, i, n);
                let mut x = v[0];
                for (k, y) in v.iter().enumerate().skip(1) {
                    let c = self.b.ins().icmp_imm_s(IntCC::Equal, i, k as i64);
                    x = self.b.ins().select(c, *y, x);
                }
                vec![x]
            }
            K::Unwrap(a, pos) => {
                let v = self.val(a);
                let bad = self.b.ins().icmp_imm_s(IntCC::Equal, v[0], 0);
                let z = self.int(0);
                self.guard(bad, *pos, Why::Empty, z, z);
                v[1..].to_vec()
            }
            K::Bin(op, a, b, pos) => self.bin(*op, a, b, *pos),
            K::Neg(a) => {
                let v = self.val(a);
                v.into_iter().map(|x| if self.b.func.dfg.value_type(x) == types::I64 { self.b.ins().ineg(x) } else { self.b.ins().fneg(x) }).collect()
            }
            K::Not(a) => {
                let x = self.val(a)[0];
                vec![self.b.ins().bxor_imm_s(x, 1)]
            }
            K::Math(m, v) => vec![self.math(*m, v)],
            K::Call(k, v) => self.call(*k, v, None),
            K::Tuple(v) | K::Vec(v) => v.iter().flat_map(|e| self.val(e)).collect(),
            K::None => self.zeros(&e.ty),
            K::Some(a) => {
                let mut v = vec![self.b.ins().iconst(types::I8, 1)];
                v.extend(self.val(a));
                v
            }
            K::IsSome(a) => {
                if self.in_mem(a) {
                    let (p, o) = self.addr(a);
                    vec![self.b.ins().load(types::I8, FL, p, o)]
                } else {
                    vec![self.val(a)[0]]
                }
            }
            K::Copy(a) => self.val(a),
            K::If(c, a, b) => {
                let ts = slot_types(&e.ty);
                let (y, n, out) = (self.b.create_block(), self.b.create_block(), self.block(&ts));
                let c = self.val(c)[0];
                self.b.ins().brif(c, y, &[], n, &[]);
                for (at, e) in [(y, a), (n, b)] {
                    self.b.switch_to_block(at);
                    if e.ty == Type::Never {
                        self.run(e);
                        self.b.ins().trap(TrapCode::user(1).unwrap());
                    } else {
                        let v = self.val(e);
                        self.go(out, &v);
                    }
                }
                self.b.switch_to_block(out);
                self.b.block_params(out).to_vec()
            }
            K::Block(l, v, last) => {
                let ts = slot_types(&e.ty);
                let out = l.map(|l| {
                    let b = self.block(&ts);
                    self.labels.insert(l, (b, Exit::Regs, e.ty.clone()));
                    b
                });
                self.stmts(v);
                let r = match last {
                    Some(x) if x.ty == Type::Never => {
                        self.run(x);
                        self.zeros(&e.ty)
                    }
                    Some(e) => self.val(e),
                    None => self.zeros(&e.ty),
                };
                if let Some(b) = out {
                    self.go(b, &r);
                    self.b.switch_to_block(b);
                    return self.b.block_params(b).to_vec();
                }
                r
            }
            K::Len(a) => {
                let (p, o) = self.addr(a);
                vec![self.b.ins().load(types::I64, FL, p, o + 8)]
            }
            K::Push(a, x) => {
                let Type::List(t) = &a.ty else { unreachable!() };
                let s = self.size(t);
                // the value to push is made first: computing it may read the same list
                let v = if t.flat() { Ok(self.val(x)) } else {
                    let p = self.temp(s);
                    self.into(x, p, 0);
                    Err(p)
                };
                let (p, o) = self.addr(a);
                let n = self.b.ins().load(types::I64, FL, p, o + 8);
                let more = self.b.ins().iadd_imm_s(n, 1);
                self.room(p, o, s, more);
                let d = self.b.ins().load(PTR, FL, p, o);
                let k = self.b.ins().imul_imm_s(n, i64::from(s));
                let q = self.b.ins().iadd(d, k);
                match v {
                    Ok(v) => self.store(&v, q, 0),
                    Err(from) => self.bytes(q, 0, from, 0, s),
                }
                self.b.ins().store(FL, more, p, o + 8);
                Vec::new()
            }
            K::Append(a, x) => {
                let Type::List(t) = &a.ty else { unreachable!() };
                let s = self.size(t);
                let (q, qo) = self.addr(x);
                let from = self.b.ins().load(PTR, FL, q, qo);
                let m = self.b.ins().load(types::I64, FL, q, qo + 8);
                let (p, o) = self.addr(a);
                let n = self.b.ins().load(types::I64, FL, p, o + 8);
                let all = self.b.ins().iadd(n, m);
                self.room(p, o, s, all);
                let d = self.b.ins().load(PTR, FL, p, o);
                let k = self.b.ins().imul_imm_s(n, i64::from(s));
                let to = self.b.ins().iadd(d, k);
                let bytes = self.b.ins().imul_imm_s(m, i64::from(s));
                self.rt(rt::copy_bytes as *const u8, &[to, from, bytes], None);
                self.b.ins().store(FL, all, p, o + 8);
                Vec::new()
            }
            K::Truncate(a, n) => {
                let n = self.val(n)[0];
                let z = self.int(0);
                let n = self.b.ins().smax(n, z);
                let (p, o) = self.addr(a);
                let have = self.b.ins().load(types::I64, FL, p, o + 8);
                let n = self.b.ins().smin(n, have);
                self.b.ins().store(FL, n, p, o + 8);
                Vec::new()
            }
            K::Reverse(a) => {
                let Type::List(t) = &a.ty else { unreachable!() };
                let s = i64::from(self.size(t));
                let (p, o) = self.addr(a);
                let (p, s) = (self.plus(p, o), self.int(s));
                self.rt(rt::reverse as *const u8, &[p, s], None);
                Vec::new()
            }
            K::SortBy(a, k) => {
                let Type::List(t) = &a.ty else { unreachable!() };
                let s = i64::from(self.size(t));
                let (q, qo) = self.addr(k);
                let (p, o) = self.addr(a);
                let Type::List(kt) = &k.ty else { unreachable!() };
                let kind = self.int(match **kt { Type::Int => 0, Type::F32 => 1, _ => 2 });
                let (p, q, s) = (self.plus(p, o), self.plus(q, qo), self.int(s));
                self.rt(rt::sort_by as *const u8, &[p, q, s, kind], None);
                Vec::new()
            }
            K::Rng(a, b) => {
                let (a, b) = (self.val(a)[0], self.val(b)[0]);
                let t = self.temp(16);
                self.rt(rt::rng as *const u8, &[a, b, t], None);
                self.load(&e.ty, t, 0)
            }
            K::Rand(a) => {
                let (p, o) = self.addr(a);
                let p = self.plus(p, o);
                vec![self.rt(rt::rand as *const u8, &[p], Some(types::F32)).unwrap()]
            }
            K::Mut(_) | K::At(..) | K::Shape(..) | K::List(_) | K::Fill(..) | K::Slice(..) => unreachable!("a value that lives in memory: {:?}", e.ty),
        }
    }
    fn room(&mut self, p: V, o: i32, stride: i32, need: V) {
        let cap = self.b.ins().load(types::I64, FL, p, o + 16);
        let (more, ok) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(more);
        let c = self.b.ins().icmp(IntCC::SignedGreaterThan, need, cap);
        self.b.ins().brif(c, more, &[], ok, &[]);
        self.b.switch_to_block(more);
        let (p, s) = (self.plus(p, o), self.int(i64::from(stride)));
        self.rt(rt::grow as *const u8, &[p, s, need], None);
        self.b.ins().jump(ok, &[]);
        self.b.switch_to_block(ok);
    }
    fn same(&mut self, t: &Type, a: &[V], b: &[V]) -> V {
        match t {
            Type::Opt(t) => {
                let f = self.b.ins().icmp(IntCC::Equal, a[0], b[0]);
                let s = self.same(t, &a[1..], &b[1..]);
                let none = self.b.ins().icmp_imm_s(IntCC::Equal, a[0], 0);
                let s = self.b.ins().bor(none, s);
                self.b.ins().band(f, s)
            }
            Type::Tuple(v) => {
                let mut all = self.b.ins().iconst(types::I8, 1);
                let mut at = 0;
                for t in v {
                    let n = slot_types(t).len();
                    let s = self.same(t, &a[at..at + n], &b[at..at + n]);
                    all = self.b.ins().band(all, s);
                    at += n;
                }
                all
            }
            _ => {
                let mut all = None;
                for (x, y) in a.iter().zip(b) {
                    let c = if self.b.func.dfg.value_type(*x).is_float() { self.b.ins().fcmp(FloatCC::Equal, *x, *y) } else { self.b.ins().icmp(IntCC::Equal, *x, *y) };
                    all = Some(match all {
                        None => c,
                        Some(a) => self.b.ins().band(a, c),
                    });
                }
                all.unwrap_or_else(|| panic!("nothing to compare {t:?}"))
            }
        }
    }
    fn bin(&mut self, op: Op, a: &E, b: &E, pos: Pos) -> Vec<V> {
        if matches!(op, Op::And | Op::Or) {
            let x = self.val(a)[0];
            let (more, out) = (self.b.create_block(), self.block(&[types::I8]));
            let v = [BlockArg::from(x)];
            if op == Op::And {
                self.b.ins().brif(x, more, &[], out, &v);
            } else {
                self.b.ins().brif(x, out, &v, more, &[]);
            }
            self.b.switch_to_block(more);
            let y = self.val(b)[0];
            self.go(out, &[y]);
            self.b.switch_to_block(out);
            return self.b.block_params(out).to_vec();
        }
        if !a.ty.flat() {
            let ((p, o), (q, qo)) = (self.addr(a), self.addr(b));
            let (t, p, q) = (self.type_id(&a.ty), self.plus(p, o), self.plus(q, qo));
            let r = self.rt(rt::same as *const u8, &[t, p, q], Some(types::I64)).unwrap();
            return vec![self.b.ins().icmp_imm_s(if op == Op::Ne { IntCC::Equal } else { IntCC::NotEqual }, r, 0)];
        }
        let (x, y) = (self.val(a), self.val(b));
        let int = a.ty == Type::Int;
        if matches!(op, Op::Eq | Op::Ne) {
            let s = self.same(&a.ty, &x, &y);
            return vec![if op == Op::Ne { self.b.ins().bxor_imm_s(s, 1) } else { s }];
        }
        if matches!(op, Op::Lt | Op::Le | Op::Gt | Op::Ge) {
            return vec![if int {
                let c = match op { Op::Lt => IntCC::SignedLessThan, Op::Le => IntCC::SignedLessThanOrEqual, Op::Gt => IntCC::SignedGreaterThan, _ => IntCC::SignedGreaterThanOrEqual };
                self.b.ins().icmp(c, x[0], y[0])
            } else {
                let c = match op { Op::Lt => FloatCC::LessThan, Op::Le => FloatCC::LessThanOrEqual, Op::Gt => FloatCC::GreaterThan, _ => FloatCC::GreaterThanOrEqual };
                self.b.ins().fcmp(c, x[0], y[0])
            }];
        }
        if int {
            let (x, y) = (x[0], y[0]);
            if matches!(op, Op::Div | Op::Rem) {
                let bad = self.b.ins().icmp_imm_s(IntCC::Equal, y, 0);
                self.guard(bad, pos, Why::Zero, x, y);
            }
            return vec![match op {
                Op::Add => self.b.ins().iadd(x, y),
                Op::Sub => self.b.ins().isub(x, y),
                Op::Mul => self.b.ins().imul(x, y),
                Op::Div => self.b.ins().sdiv(x, y),
                _ => self.b.ins().srem(x, y),
            }];
        }
        let n = x.len().max(y.len());
        (0..n).map(|k| {
            let (x, y) = (x[k.min(x.len() - 1)], y[k.min(y.len() - 1)]);
            match op {
                Op::Add => self.b.ins().fadd(x, y),
                Op::Sub => self.b.ins().fsub(x, y),
                Op::Mul => self.b.ins().fmul(x, y),
                Op::Div => self.b.ins().fdiv(x, y),
                _ => self.rt(rt::rem as *const u8, &[x, y], Some(types::F32)).unwrap(),
            }
        }).collect()
    }
    fn math(&mut self, m: Math, v: &[E]) -> V {
        let a: Vec<V> = v.iter().map(|e| self.val(e)[0]).collect();
        let x = a[0];
        if v[0].ty == Type::F64 {
            let p = match m {
                Math::Sin => rt::sin64 as *const u8,
                Math::Cos => rt::cos64 as *const u8,
                Math::Tan => rt::tan64 as *const u8,
                Math::Asin => rt::asin64 as *const u8,
                Math::Acos => rt::acos64 as *const u8,
                Math::Atan => rt::atan64 as *const u8,
                Math::Exp => rt::exp64 as *const u8,
                Math::Ln => rt::ln64 as *const u8,
                Math::Round => rt::round64 as *const u8,
                Math::Atan2 => rt::atan264 as *const u8,
                Math::Powf => rt::powf64 as *const u8,
                Math::Hypot => rt::hypot64 as *const u8,
                _ => std::ptr::null(),
            };
            if !p.is_null() {
                return self.rt(p, &a, Some(types::F64)).unwrap();
            }
        }
        let f = |g: &mut Self, p: *const u8| g.rt(p, &a, Some(types::F32)).unwrap();
        match m {
            Math::BitAnd => self.b.ins().band(x, a[1]),
            Math::BitOr => self.b.ins().bor(x, a[1]),
            Math::BitXor => self.b.ins().bxor(x, a[1]),
            Math::Shl => self.b.ins().ishl(x, a[1]),
            Math::Shr => self.b.ins().ushr(x, a[1]),
            Math::TrailingZeros => self.b.ins().ctz(x),
            Math::ReverseBits => self.b.ins().bitrev(x),
            Math::Sin => f(self, rt::sin as *const u8),
            Math::Cos => f(self, rt::cos as *const u8),
            Math::Tan => f(self, rt::tan as *const u8),
            Math::Asin => f(self, rt::asin as *const u8),
            Math::Acos => f(self, rt::acos as *const u8),
            Math::Atan => f(self, rt::atan as *const u8),
            Math::Exp => f(self, rt::exp as *const u8),
            Math::Ln => f(self, rt::ln as *const u8),
            Math::Round => f(self, rt::round as *const u8),
            Math::Atan2 => f(self, rt::atan2 as *const u8),
            Math::Powf => f(self, rt::powf as *const u8),
            Math::Hypot => f(self, rt::hypot as *const u8),
            Math::RemEuclid => f(self, rt::rem_euclid as *const u8),
            Math::Powi => match v[1].k {
                K::I(2) => self.b.ins().fmul(x, x),
                K::I(3) => {
                    let y = self.b.ins().fmul(x, x);
                    self.b.ins().fmul(y, x)
                }
                _ => f(self, rt::powi as *const u8),
            },
            Math::Sqrt => self.b.ins().sqrt(x),
            Math::Abs => self.b.ins().fabs(x),
            Math::Floor => self.b.ins().floor(x),
            Math::Ceil => self.b.ins().ceil(x),
            Math::Trunc => self.b.ins().trunc(x),
            Math::Fract => {
                let t = self.b.ins().trunc(x);
                self.b.ins().fsub(x, t)
            }
            Math::Signum => {
                let one = self.b.ins().f32const(1.0);
                let s = self.b.ins().fcopysign(one, x);
                let n = self.b.ins().fcmp(FloatCC::Unordered, x, x);
                self.b.ins().select(n, x, s)
            }
            // if one side is not a number, the other side
            Math::Min | Math::Max => {
                let c = self.b.ins().fcmp(if m == Math::Min { FloatCC::LessThan } else { FloatCC::GreaterThan }, x, a[1]);
                let n = self.b.ins().fcmp(FloatCC::Unordered, a[1], a[1]);
                let c = self.b.ins().bor(c, n);
                self.b.ins().select(c, x, a[1])
            }
            Math::Finite => {
                let t = self.b.ins().fabs(x);
                let i = if v[0].ty == Type::F64 { self.b.ins().f64const(f64::INFINITY) } else { self.b.ins().f32const(f32::INFINITY) };
                self.b.ins().fcmp(FloatCC::LessThan, t, i)
            }
            Math::F32 => if v[0].ty == Type::F64 { self.b.ins().fdemote(types::F32, x) } else { self.b.ins().fcvt_from_sint(types::F32, x) },
            Math::F64 => if v[0].ty == Type::F32 { self.b.ins().fpromote(types::F64, x) } else { self.b.ins().fcvt_from_sint(types::F64, x) },
            Math::Int => if v[0].ty == Type::Bool { self.b.ins().uextend(types::I64, x) } else { self.b.ins().fcvt_to_sint_sat(types::I64, x) },
            Math::IntMin => self.b.ins().smin(x, a[1]),
            Math::IntMax => self.b.ins().smax(x, a[1]),
            Math::IntAbs => self.b.ins().iabs(x),
            Math::IntRemEuclid => {
                let bad = self.b.ins().icmp_imm_s(IntCC::Equal, a[1], 0);
                self.guard(bad, self.f.pos, Why::Zero, x, a[1]);
                let r = self.b.ins().srem(x, a[1]);
                let up = self.b.ins().iabs(a[1]);
                let up = self.b.ins().iadd(r, up);
                let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, r, 0);
                self.b.ins().select(neg, up, r)
            }
            Math::FloatBits => {
                let b = self.b.ins().bitcast(types::I32, MemFlagsData::new(), x);
                self.b.ins().uextend(types::I64, b)
            }
        }
    }
}
