mod buffers;
mod closures;
mod enums;
mod ffi;
mod io;
mod numeric;

use std::rc::Rc;

use cranelift::prelude::IntCC;
use cranelift_codegen::ir::{StackSlotData, StackSlotKind, TrapCode};
use cranelift_module::{DataDescription, Linkage, Module};
use cranelift_object::ObjectModule;
use ir::{BlockId, CallArg, Inst, LocalId, Operand, Place, PlaceRoot, Terminator};
use symbols::interner::Symbol;
use syntax::ast;

use crate::*;
use errors::{Diagnostic, SimpleSpan};

enum ResolvedPlace {
    Memory(Value, Rc<Layout>),
    ScalarVar(LocalId, Rc<Layout>),
}

pub(crate) struct FunctionTranslator<'a> {
    module: &'a mut ObjectModule,
    builder: FunctionBuilder<'a>,
    fn_env: &'a FuncEnv,
    global_vars: &'a GlobalVars,
    store: &'a TypeStorage,
    layouts: &'a mut Layouts,
    return_slot: Option<Value>,
    foreign_result: Option<crate::ffi::RegisterAggregate>,
    writebacks: Vec<(Variable, Value)>,
    ptr_type: Type,
    /// One Cranelift `Variable` per MIR `LocalId` (None for zero-sized `Nil`/`Void` locals).
    vars: Vec<Option<Variable>>,
    /// Cached layout per MIR `LocalId` (`None` when zero-sized).
    local_layouts: Vec<Option<Rc<Layout>>>,
    /// Pre-allocated stack slot address (in entry block) for indirect locals owning storage.
    slots: Vec<Option<Value>>,
    /// Cranelift block for each MIR `BlockId`.
    blocks: Vec<Block>,
}

impl<'a> FunctionTranslator<'a> {
    pub fn new(
        module: &'a mut ObjectModule,
        builder: FunctionBuilder<'a>,
        fn_env: &'a FuncEnv,
        global_vars: &'a GlobalVars,
        store: &'a TypeStorage,
        layouts: &'a mut Layouts,
    ) -> Self {
        let ptr_type = module.target_config().pointer_type();
        Self {
            module,
            builder,
            fn_env,
            global_vars,
            store,
            ptr_type,
            layouts,
            return_slot: None,
            foreign_result: None,
            writebacks: Vec::new(),
            vars: Vec::new(),
            local_layouts: Vec::new(),
            slots: Vec::new(),
            blocks: Vec::new(),
        }
    }

    pub fn translate_func(mut self, func: &ir::Function) -> Result<(), Diagnostic> {
        // Compute layouts for every local (also validates recursive/infinite layouts!).
        let mut local_layouts = Vec::with_capacity(func.locals.len());
        for local in &func.locals {
            let layout = self.layouts.get(&local.ty, self.store)?;
            local_layouts.push((layout.size > 0).then_some(layout));
        }
        self.local_layouts = local_layouts;

        // Determine which indirect locals own independent stack storage.
        let owns_slot = compute_owned_slots(func, &self.local_layouts);

        // Pre-create one Cranelift block per MIR block.
        self.blocks = (0..func.blocks.len())
            .map(|_| self.builder.create_block())
            .collect();
        let entry = self.blocks[0];
        self.builder.append_block_params_for_function_params(entry);
        self.builder.switch_to_block(entry);

        // Declare Cranelift variables for all non-zero-sized locals and allocate owned slots.
        self.vars = Vec::with_capacity(func.locals.len());
        self.slots = vec![None; func.locals.len()];
        for (i, layout) in self.local_layouts.clone().iter().enumerate() {
            if let Some(layout) = layout {
                let var = Variable::new(i);
                let cl_ty = layout.scalar.unwrap_or(self.ptr_type);
                self.builder.declare_var(var, cl_ty);
                self.vars.push(Some(var));
                if owns_slot[i] {
                    let addr = self.allocate(layout);
                    self.slots[i] = Some(addr);
                    self.builder.def_var(var, addr);
                }
            } else {
                self.vars.push(None);
            }
        }

        // Unpack function parameters.
        let foreign = self.fn_env.foreign.get(&func.prototype.name);
        self.foreign_result = foreign.and_then(|abi| abi.result.clone());
        let indirect_ret = self.layouts.get(&func.prototype.ty, self.store)?.indirect()
            && self.foreign_result.is_none();
        let inputs = self.builder.block_params(entry).to_vec();
        if indirect_ret {
            self.return_slot = Some(inputs[0]);
        }
        let mut index = usize::from(indirect_ret);
        for (i, (&param_id, param)) in func.params.iter().zip(&func.prototype.params).enumerate() {
            let layout = self.layouts.value(&param.ty, self.store)?;
            let var = self.var(param_id);
            if let Some(aggregate) = foreign.and_then(|abi| abi.params[i].as_ref()) {
                let end = index + aggregate.lanes.len();
                let value = self.unpack_foreign(&inputs[index..end], &layout, aggregate);
                self.builder.def_var(var, value);
                index = end;
                continue;
            }
            let input = inputs[index];
            index += 1;
            let value = if param.mode == ast::ParamMode::Mutate && !layout.indirect() {
                self.writebacks.push((var, input));
                self.read_at(input, &layout)
            } else {
                input
            };
            self.builder.def_var(var, value);
        }

        // Translate every MIR basic block.
        for (bb_idx, block) in func.blocks.iter().enumerate() {
            if bb_idx > 0 {
                self.builder.switch_to_block(self.blocks[bb_idx]);
            }
            for inst in &block.insts {
                self.translate_inst(inst, &func.locals)?;
            }
            self.translate_term(&block.term, &func.locals)?;
        }

        self.builder.seal_all_blocks();
        self.builder.finalize();
        Ok(())
    }

    fn var(&self, id: LocalId) -> Variable {
        self.vars[id.index()].expect("non-zero-sized local")
    }

    fn block(&self, id: BlockId) -> Block {
        self.blocks[id.index()]
    }

    fn eval_operand(&mut self, op: &Operand) -> Result<Value, Diagnostic> {
        match op {
            Operand::Local(id) => match self.vars[id.index()] {
                Some(var) => Ok(self.builder.use_var(var)),
                None => Ok(self.null()),
            },
            Operand::Global(name, ty) => {
                let ptr = self.global_ptr(*name, ty.span)?;
                let layout = self.layouts.value(ty, self.store)?;
                Ok(self.read_at(ptr, &layout))
            }
            Operand::Const(lit, _ty) => Ok(match lit {
                ast::Literal::Int(i) => self.builder.ins().iconst(types::I64, *i),
                ast::Literal::Float(f) => self.builder.ins().f64const(f.into_inner()),
                ast::Literal::Bool(b) => self.builder.ins().iconst(types::I8, i64::from(*b)),
                ast::Literal::Nil => self.null(),
                ast::Literal::Str(_) => unreachable!("string literals lower to Inst::StringLit"),
            }),
        }
    }

    /// Resolve a `Place` into either a memory address or a scalar SSA local variable.
    fn resolve_place(
        &mut self,
        place: &Place,
        locals: &[ir::LocalDecl],
    ) -> Result<ResolvedPlace, Diagnostic> {
        let root_ty = place.root_ty(locals);
        let mut layout = self.layouts.value(&root_ty, self.store)?;
        match place.root {
            PlaceRoot::Local(id) if layout.scalar.is_some() => {
                // Single-field scalar wrappers (Int.value, Bool.value, etc.) share the scalar var.
                let leaf = self.layouts.value(&place.ty, self.store)?;
                Ok(ResolvedPlace::ScalarVar(id, leaf))
            }
            PlaceRoot::Local(id) => {
                let mut addr = self.builder.use_var(self.var(id));
                for (field, _) in &place.fields {
                    if layout.scalar.is_some() {
                        break;
                    }
                    let (offset, child) = layout.field(field, place.span)?;
                    addr = self.field_addr(addr, offset);
                    layout = child.clone();
                }
                Ok(ResolvedPlace::Memory(addr, layout))
            }
            PlaceRoot::Global(name, _) => {
                let mut addr = self.global_ptr(name, place.span)?;
                for (field, _) in &place.fields {
                    if layout.scalar.is_some() {
                        break;
                    }
                    let (offset, child) = layout.field(field, place.span)?;
                    addr = self.field_addr(addr, offset);
                    layout = child.clone();
                }
                Ok(ResolvedPlace::Memory(addr, layout))
            }
        }
    }

    fn store_result(&mut self, dst: LocalId, val: Value, layout: &Layout) {
        if let Some(slot_addr) = self.slots[dst.index()] {
            if val != slot_addr {
                self.write_at(slot_addr, val, layout);
            }
        } else if let Some(var) = self.vars[dst.index()] {
            self.builder.def_var(var, val);
        }
    }

    fn translate_inst(&mut self, inst: &Inst, locals: &[ir::LocalDecl]) -> Result<(), Diagnostic> {
        match inst {
            Inst::Assign { dst, src, snapshot } => {
                let Some(layout) = self.local_layouts[dst.index()].clone() else {
                    return Ok(());
                };
                let val = self.eval_operand(src)?;
                if let Some(slot_addr) = self.slots[dst.index()] {
                    if val != slot_addr {
                        self.write_at(slot_addr, val, &layout);
                    }
                } else if *snapshot && layout.indirect() {
                    let copy = self.snapshot(val, &layout);
                    self.builder.def_var(self.var(*dst), copy);
                } else {
                    self.builder.def_var(self.var(*dst), val);
                }
            }
            Inst::ReadPlace { dst, src, snapshot } => {
                let Some(layout) = self.local_layouts[dst.index()].clone() else {
                    return Ok(());
                };
                let val = match self.resolve_place(src, locals)? {
                    ResolvedPlace::Memory(addr, leaf) => self.read_at(addr, &leaf),
                    ResolvedPlace::ScalarVar(id, _) => self.builder.use_var(self.var(id)),
                };
                if let Some(slot_addr) = self.slots[dst.index()] {
                    if val != slot_addr {
                        self.write_at(slot_addr, val, &layout);
                    }
                } else if *snapshot && layout.indirect() {
                    let copy = self.snapshot(val, &layout);
                    self.builder.def_var(self.var(*dst), copy);
                } else {
                    self.builder.def_var(self.var(*dst), val);
                }
            }
            Inst::WritePlace { dst, src } => {
                let val = self.eval_operand(src)?;
                match self.resolve_place(dst, locals)? {
                    ResolvedPlace::Memory(addr, leaf) => self.write_at(addr, val, &leaf),
                    ResolvedPlace::ScalarVar(id, _) => self.builder.def_var(self.var(id), val),
                }
            }
            Inst::CopyValue { dst, src, ty } => {
                let layout = self.layouts.value(ty, self.store)?;
                let source = self.eval_operand(src)?;
                if let Some(slot_addr) = self.slots[dst.index()] {
                    if source != slot_addr {
                        self.write_at(slot_addr, source, &layout);
                    }
                    self.retain_fields(slot_addr, &layout);
                } else {
                    let copy = self.copy_value(source, &layout);
                    self.builder.def_var(self.var(*dst), copy);
                }
            }
            Inst::UnaryOp {
                dst, op, operand, ..
            } => {
                let rhs = self.eval_operand(operand)?;
                let res = match op {
                    ast::UnaryOp::Neg if self.builder.func.dfg.value_type(rhs).is_float() => {
                        self.builder.ins().fneg(rhs)
                    }
                    ast::UnaryOp::Neg => self.builder.ins().ineg(rhs),
                    ast::UnaryOp::Not => self.builder.ins().icmp_imm(IntCC::Equal, rhs, 0),
                    ast::UnaryOp::Pos => rhs,
                };
                self.builder.def_var(self.var(*dst), res);
            }
            Inst::Record { dst, ty, fields } => {
                let layout = self.layouts.value(ty, self.store)?;
                if layout.fields.len() != fields.len() {
                    return Err(unsupported(
                        ty.span,
                        "Record initializer does not match layout",
                    ));
                }
                if layout.scalar.is_some() {
                    let val = self.eval_operand(&fields[0].1)?;
                    self.builder.def_var(self.var(*dst), val);
                    return Ok(());
                }
                let storage = self.alloc_or(self.slots[dst.index()], &layout);
                for ((_, offset, field), (_, op)) in layout.fields.iter().zip(fields) {
                    let val = self.eval_operand(op)?;
                    let addr = self.field_addr(storage, *offset);
                    self.write_at(addr, val, field);
                }
                self.store_result(*dst, storage, &layout);
            }
            Inst::EnumCase {
                dst,
                ty,
                case,
                payload,
            } => {
                let layout = self.layouts.value(ty, self.store)?;
                let payload_val = payload
                    .as_ref()
                    .map(|op| self.eval_operand(op))
                    .transpose()?;
                let dest = self.slots[dst.index()];
                let storage = self.translate_case(&layout, *case, payload_val, dest);
                self.store_result(*dst, storage, &layout);
            }
            Inst::EnumPayload {
                dst,
                subject,
                subject_ty,
                case,
                span,
                ..
            } => {
                let Some(dst_layout) = self.local_layouts[dst.index()].clone() else {
                    return Ok(());
                };
                let subj = self.eval_operand(subject)?;
                let layout = self.layouts.value(subject_ty, self.store)?;
                let (offset, field) = layout.field(case, *span)?;
                let addr = self.field_addr(subj, offset);
                let val = self.read_at(addr, field);
                self.store_result(*dst, val, &dst_layout);
            }
            Inst::ArrayLit {
                dst,
                elem_ty,
                ty,
                items,
                span,
            } => {
                let layout = self.layouts.value(ty, self.store)?;
                let item_vals = items
                    .iter()
                    .map(|op| self.eval_operand(op))
                    .collect::<Result<Vec<_>, _>>()?;
                let dest = self.slots[dst.index()];
                let storage = self.array_literal(elem_ty, &layout, &item_vals, *span, dest)?;
                self.store_result(*dst, storage, &layout);
            }
            Inst::StringLit {
                dst,
                ty,
                bytes,
                span,
            } => {
                let layout = self.layouts.value(ty, self.store)?;
                let dest = self.slots[dst.index()];
                let storage = self.string_bytes(&layout, bytes, *span, dest)?;
                self.store_result(*dst, storage, &layout);
            }
            Inst::MakeFnVal {
                dst,
                ty,
                func,
                span,
            } => {
                let layout = self.layouts.value(ty, self.store)?;
                let dest = self.slots[dst.index()];
                let storage = self.make_function_value(*func, &layout, *span, dest)?;
                self.store_result(*dst, storage, &layout);
            }
            Inst::MakeClosure {
                dst,
                ty,
                func,
                captures,
                env_ty,
                destructor,
                stack_env,
                span,
            } => {
                let layout = self.layouts.value(ty, self.store)?;
                let cap_vals = captures
                    .iter()
                    .map(|op| self.eval_operand(op))
                    .collect::<Result<Vec<_>, _>>()?;
                let dest = self.slots[dst.index()];
                let env_slot = stack_env.and_then(|id| self.slots[id.index()]);
                let storage = self.make_closure_value(
                    *func,
                    &cap_vals,
                    *env_ty,
                    *destructor,
                    &layout,
                    *span,
                    dest,
                    env_slot,
                )?;
                self.store_result(*dst, storage, &layout);
            }
            Inst::DropClosure { value, span } => {
                let addr = self.eval_operand(value)?;
                self.release_closure(addr, *span)?;
            }
            Inst::Builtin {
                dst,
                name,
                args,
                ret_ty,
                span,
            } => {
                let arg_vals = args
                    .iter()
                    .map(|op| self.eval_operand(op))
                    .collect::<Result<Vec<_>, _>>()?;
                let val = self
                    .translate_builtin(name.as_str(), &arg_vals, *span)?
                    .ok_or_else(|| unsupported(*span, format!("Unknown builtin: {name}")))?;
                if let Some(id) = dst {
                    let layout = self.layouts.get(ret_ty, self.store)?;
                    if layout.size > 0 {
                        self.store_result(*id, val, &layout);
                    }
                }
            }
            Inst::BufferOp {
                dst,
                op,
                elem_ty,
                args,
                checked,
                span,
            } => {
                let arg_vals = args
                    .iter()
                    .map(|op| self.eval_operand(op))
                    .collect::<Result<Vec<_>, _>>()?;
                let dest = dst.and_then(|id| self.slots[id.index()]);
                let val = self.buffer_call(*op, elem_ty, &arg_vals, *checked, *span, dest)?;
                if let Some(id) = dst
                    && let Some(layout) = self.local_layouts[id.index()].clone()
                {
                    self.store_result(*id, val, &layout);
                }
            }
            Inst::Call {
                dst,
                callee,
                args,
                ret_ty,
                span,
            } => {
                self.translate_call(None, Some(*callee), args, ret_ty, *dst, *span, locals)?;
            }
            Inst::CallIndirect {
                dst,
                callee,
                args,
                ret_ty,
                span,
            } => {
                let target = self.eval_operand(callee)?;
                self.translate_call(Some(target), None, args, ret_ty, *dst, *span, locals)?;
            }
        }
        Ok(())
    }

    fn translate_term(
        &mut self,
        term: &Terminator,
        locals: &[ir::LocalDecl],
    ) -> Result<(), Diagnostic> {
        match term {
            Terminator::Jump(bb) => {
                let target = self.block(*bb);
                self.builder.ins().jump(target, &[]);
            }
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => {
                let c = self.eval_operand(cond)?;
                let t = self.block(*then_bb);
                let e = self.block(*else_bb);
                self.builder.ins().brif(c, t, &[], e, &[]);
            }
            Terminator::Switch {
                subject,
                subject_ty,
                arms,
                span,
            } => {
                let subj = self.eval_operand(subject)?;
                let layout = self.layouts.value(subject_ty, self.store)?;
                self.translate_switch(subj, &layout, arms, *span)?;
            }
            Terminator::Return(val) => {
                let ret_vals = if let Some(op) = val {
                    let value = self.eval_operand(op)?;
                    let ty = op.ty(locals);
                    if let Some(aggregate) = self.foreign_result.clone() {
                        let layout = self.layouts.value(&ty, self.store)?;
                        self.pack_foreign(value, &layout, &aggregate)
                    } else if let Some(destination) = self.return_slot {
                        let layout = self.layouts.value(&ty, self.store)?;
                        if value != destination {
                            self.write_at(destination, value, &layout);
                        }
                        Vec::new()
                    } else {
                        vec![value]
                    }
                } else {
                    Vec::new()
                };
                self.finish_return(&ret_vals);
            }
            Terminator::Unreachable => {
                self.builder.ins().trap(TrapCode::UnreachableCodeReached);
            }
        }
        Ok(())
    }

    fn translate_builtin(
        &mut self,
        name: &str,
        args: &[Value],
        span: SimpleSpan,
    ) -> Result<Option<Value>, Diagnostic> {
        if name.starts_with("Builtin_io_") {
            return self.io_builtin(name, args, span).map(Some);
        }
        if let Some(value) = self.translate_numeric_builtin(name, args) {
            return Ok(Some(value));
        }
        match (name, args) {
            ("Builtin_write_byte", [byte]) => {
                let arg = self.builder.ins().uextend(types::I32, *byte);
                self.call_imported("putchar", &[arg], Some(types::I32), span)?;
                Ok(Some(self.null()))
            }
            ("Builtin_test_fail", []) => {
                let code = self.builder.ins().iconst(types::I32, 1);
                self.call_imported("exit", &[code], None, span)?;
                Ok(Some(self.null()))
            }
            _ => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn translate_call(
        &mut self,
        indirect_target: Option<Value>,
        func_name: Option<Symbol>,
        args: &[CallArg],
        ret_ty: &ty::Type,
        dst: Option<LocalId>,
        span: SimpleSpan,
        locals: &[ir::LocalDecl],
    ) -> Result<(), Diagnostic> {
        let foreign = func_name.and_then(|name| self.fn_env.foreign.get(&name).cloned());
        let foreign_result = foreign.as_ref().and_then(|abi| abi.result.as_ref());
        let result = self.layouts.get(ret_ty, self.store)?;
        let dst_slot = dst.and_then(|id| self.slots[id.index()]);
        let destination = (result.indirect() && foreign_result.is_none())
            .then(|| self.alloc_or(dst_slot, &result));

        let mut arg_values = Vec::with_capacity(args.len() + 1);
        arg_values.extend(destination);
        let mut scalar_writebacks: Vec<(LocalId, Value, Rc<Layout>)> = Vec::new();

        for (index, arg) in args.iter().enumerate() {
            match arg {
                CallArg::Mut(place) => match self.resolve_place(place, locals)? {
                    ResolvedPlace::Memory(addr, _) => arg_values.push(addr),
                    ResolvedPlace::ScalarVar(id, layout) => {
                        let cur = self.builder.use_var(self.var(id));
                        let slot = self.allocate(&layout);
                        self.write_at(slot, cur, &layout);
                        scalar_writebacks.push((id, slot, layout));
                        arg_values.push(slot);
                    }
                },
                CallArg::Val { op, snapshot } => {
                    let val = self.eval_operand(op)?;
                    let ty = op.ty(locals);
                    let layout = self.layouts.value(&ty, self.store)?;
                    if let Some(aggregate) =
                        foreign.as_ref().and_then(|abi| abi.params[index].as_ref())
                    {
                        arg_values.extend(self.pack_foreign(val, &layout, aggregate));
                        continue;
                    }
                    let val = if *snapshot && layout.indirect() {
                        self.snapshot(val, &layout)
                    } else {
                        val
                    };
                    arg_values.push(val);
                }
            }
        }

        let returned = if let Some(target) = indirect_target {
            self.invoke_function_value(target, &arg_values, destination.is_some(), result.scalar)
        } else {
            let name = func_name.expect("direct callee");
            let func_ref = self.lookup_func(name, span)?;
            let inst = self.builder.ins().call(func_ref, &arg_values);
            if let Some(aggregate) = foreign_result {
                let lanes = self.builder.inst_results(inst).to_vec();
                Some(self.unpack_foreign(&lanes, &result, aggregate))
            } else {
                self.builder.inst_results(inst).first().copied()
            }
        };

        for (id, addr, layout) in scalar_writebacks {
            let updated = self.read_at(addr, &layout);
            self.builder.def_var(self.var(id), updated);
        }

        if let Some(id) = dst
            && result.size > 0
            && let Some(val) = destination.or(returned)
        {
            self.store_result(id, val, &result);
        }
        Ok(())
    }

    pub(super) fn alloc_or(&mut self, dest: Option<Value>, layout: &Layout) -> Value {
        dest.unwrap_or_else(|| self.allocate(layout))
    }

    fn allocate(&mut self, layout: &Layout) -> Value {
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            layout.size,
            layout.align.trailing_zeros() as u8,
        ));
        self.builder.ins().stack_addr(self.ptr_type, slot, 0)
    }

    fn read_at(&mut self, addr: Value, layout: &Layout) -> Value {
        match layout.scalar {
            Some(ty) => self.builder.ins().load(ty, MemFlags::trusted(), addr, 0),
            None => addr,
        }
    }

    fn write_at(&mut self, addr: Value, value: Value, layout: &Layout) {
        if layout.indirect() {
            self.builder.emit_small_memory_copy(
                self.module.target_config(),
                addr,
                value,
                layout.size.into(),
                layout.align,
                layout.align,
                false,
                MemFlags::trusted(),
            );
        } else {
            self.builder
                .ins()
                .store(MemFlags::trusted(), value, addr, 0);
        }
    }

    fn snapshot(&mut self, value: Value, layout: &Layout) -> Value {
        if !layout.indirect() {
            return value;
        }
        let storage = self.allocate(layout);
        self.write_at(storage, value, layout);
        storage
    }

    fn finish_return(&mut self, values: &[Value]) {
        for &(var, addr) in &self.writebacks {
            let value = self.builder.use_var(var);
            self.builder
                .ins()
                .store(MemFlags::trusted(), value, addr, 0);
        }
        self.builder.ins().return_(values);
    }

    fn global_ptr(&mut self, name: Symbol, span: SimpleSpan) -> Result<Value, Diagnostic> {
        let data_id = self
            .global_vars
            .get(&name)
            .ok_or_else(|| Diagnostic::error(span, format!("Undefined variable: {name}")))?;
        let global_ptr = self
            .module
            .declare_data_in_func(*data_id, self.builder.func);
        Ok(self.builder.ins().global_value(self.ptr_type, global_ptr))
    }

    fn lookup_func(
        &mut self,
        name: Symbol,
        span: SimpleSpan,
    ) -> Result<cranelift_codegen::ir::FuncRef, Diagnostic> {
        let id = self
            .fn_env
            .ids
            .get(&name)
            .ok_or_else(|| Diagnostic::error(span, format!("Undefined function: {name}")))?;
        Ok(self.module.declare_func_in_func(*id, self.builder.func))
    }

    fn make_signature(&self, args: &[Value], result: Option<Type>) -> Signature {
        let mut sig = self.module.make_signature();
        sig.params.extend(
            args.iter()
                .map(|arg| AbiParam::new(self.builder.func.dfg.value_type(*arg))),
        );
        sig.returns.extend(result.map(AbiParam::new));
        sig
    }

    fn call_imported(
        &mut self,
        name: &str,
        args: &[Value],
        result: Option<Type>,
        span: SimpleSpan,
    ) -> Result<Option<Value>, Diagnostic> {
        let sig = self.make_signature(args, result);
        let id = self
            .module
            .declare_function(name, Linkage::Import, &sig)
            .map_err(module_error(span))?;
        let func_ref = self.module.declare_func_in_func(id, self.builder.func);
        let call = self.builder.ins().call(func_ref, args);
        Ok(self.builder.inst_results(call).first().copied())
    }

    fn call_imported_val(
        &mut self,
        name: &str,
        args: &[Value],
        result: Type,
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        Ok(self.call_imported(name, args, Some(result), span)?.unwrap())
    }

    fn field_addr(&mut self, base: Value, offset: u32) -> Value {
        self.builder.ins().iadd_imm(base, i64::from(offset))
    }

    fn load_ptr(&mut self, base: Value, offset: i32) -> Value {
        self.builder
            .ins()
            .load(self.ptr_type, MemFlags::trusted(), base, offset)
    }

    fn try_emit_if(
        &mut self,
        cond: Value,
        body: impl FnOnce(&mut Self) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let then_bb = self.builder.create_block();
        let done_bb = self.builder.create_block();
        self.builder.ins().brif(cond, then_bb, &[], done_bb, &[]);
        self.builder.seal_block(then_bb);
        self.builder.switch_to_block(then_bb);
        body(self)?;
        self.builder.ins().jump(done_bb, &[]);
        self.builder.seal_block(done_bb);
        self.builder.switch_to_block(done_bb);
        Ok(())
    }

    fn emit_if(&mut self, cond: Value, body: impl FnOnce(&mut Self)) {
        let _ = self.try_emit_if(cond, |this| {
            body(this);
            Ok(())
        });
    }

    fn trap_if(&mut self, lhs: Value, cc: IntCC, rhs: Value, code: TrapCode) {
        let bad = self.builder.ins().icmp(cc, lhs, rhs);
        self.builder.ins().trapnz(bad, code);
    }

    fn trap_if_imm(&mut self, value: Value, cc: IntCC, imm: i64, code: TrapCode) {
        let bad = self.builder.ins().icmp_imm(cc, value, imm);
        self.builder.ins().trapnz(bad, code);
    }

    fn null(&mut self) -> Value {
        self.builder.ins().iconst(self.ptr_type, 0)
    }
}

/// Mark indirect locals that own a stack slot rather than holding a borrowed/aliased pointer.
fn compute_owned_slots(func: &ir::Function, layouts: &[Option<Rc<Layout>>]) -> Vec<bool> {
    let mut owns = vec![false; func.locals.len()];
    let mut mark = |id: LocalId| {
        let idx = id.index();
        if func.locals[idx].param_mode.is_none()
            && layouts[idx].as_ref().is_some_and(|l| l.indirect())
        {
            owns[idx] = true;
        }
    };
    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                Inst::Record { dst, .. }
                | Inst::EnumCase { dst, .. }
                | Inst::ArrayLit { dst, .. }
                | Inst::StringLit { dst, .. }
                | Inst::MakeFnVal { dst, .. }
                | Inst::CopyValue { dst, .. } => mark(*dst),
                Inst::MakeClosure { dst, stack_env, .. } => {
                    mark(*dst);
                    if let Some(env) = stack_env {
                        mark(*env);
                    }
                }
                Inst::Assign {
                    dst,
                    snapshot: true,
                    ..
                }
                | Inst::ReadPlace {
                    dst,
                    snapshot: true,
                    ..
                } => mark(*dst),
                Inst::WritePlace { dst, .. } => {
                    if let PlaceRoot::Local(id) = dst.root {
                        mark(id);
                    }
                }
                Inst::Call { dst: Some(id), .. } | Inst::CallIndirect { dst: Some(id), .. } => {
                    mark(*id)
                }
                Inst::BufferOp {
                    dst: Some(id),
                    op: syntax::ty::BufferOp::Take,
                    ..
                } => mark(*id),
                _ => {}
            }
        }
    }
    owns
}
