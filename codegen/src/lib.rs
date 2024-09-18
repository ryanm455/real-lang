use std::borrow::BorrowMut;
use std::cell::Ref;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::RwLock;

use codegen::ir::Function;
use cranelift::prelude::FloatCC;
use cranelift::prelude::IntCC;
use cranelift::prelude::*;
use cranelift_module::DataDescription;
use cranelift_module::Linkage;
use cranelift_module::Module;
use cranelift_object::ObjectBuilder;
use cranelift_object::ObjectModule;
use ir::cfg::BasicBlock;
use ir::FloatPrecision;
use ir::IntSize;
use ir::IntType;
use ir::IrCompiler;
use ir::IrExprKind;
use ir::IrValue;
use ir::Jump;
use ir::Return;
use ir::Store;
use ir::{IrExpr, IrFunction, IrInstruction, IrType};
use match_cast::match_cast;
use match_cast::match_down;
use syntax::parser::UnaryOp;
use syntax::parser::{AstValue, BinOp};
use target_lexicon::Triple;
use types::I32;

pub struct Compiler {
    ir: RefCell<IrCompiler>,
    module: RefCell<ObjectModule>,
}

impl Compiler {
    pub fn new(ir: IrCompiler) -> Self {
        let triple = Triple::host();

        let mut flag_builder = settings::builder();
        flag_builder.set("use_colocated_libcalls", "false").unwrap();
        flag_builder.set("is_pic", "false").unwrap();
        let isa_builder = cranelift_codegen::isa::lookup(triple).unwrap();
        let isa = isa_builder
            .finish(settings::Flags::new(flag_builder))
            .unwrap();

        // Set up the Cranelift context with an ObjectModule
        let builder = ObjectBuilder::new(
            isa,
            "example_module",
            cranelift_module::default_libcall_names(),
        )
        .unwrap();

        Self {
            ir: RefCell::new(ir),
            module: RefCell::new(ObjectModule::new(builder)),
        }
    }

    pub fn compile(&mut self) -> Result<(), CompileError> {
        let ir_ref = self.ir.borrow();
        let ir_func = ir_ref
            .functions
            .get("main")
            .ok_or_else(|| CompileError::UndefinedFunction("main".to_string()))?;

        self.create_function(&ir_func)?;

        Ok(())
    }

    pub fn output(self) -> Result<Vec<u8>, CompileError> {
        let finished_object = {
            let module = self.module.into_inner();
            module.finish() // Finish the object
        };
        finished_object.emit().map_err(CompileError::EmissionError)
    }

    fn compile_block(
        &self,
        block: &Block,
        ir_block_id: usize,
        builder: &mut FunctionBuilder,
        variables: &mut HashMap<String, Variable>,
        blocks: &mut HashMap<usize, Block>,
    ) -> Result<(), CompileError> {
        let ir_ref = self.ir.borrow();
        let ir_block = ir_ref.cfg.get_block(ir_block_id);

        builder.switch_to_block(*block);

        for inst in &ir_block.instructions {
            let inst_ = inst.as_ref().as_any();

            if let Some(Return { ref value }) = inst_.downcast_ref::<Return>() {
                let comp = if let Some(expr) = value {
                    vec![self.compile_expr(&expr, builder, variables)?]
                } else {
                    vec![]
                };
                builder.ins().return_(comp.as_slice());
            } else if let Some(Jump { target }) = inst_.downcast_ref::<Jump>() {
                builder.ins().jump(
                    blocks.get(target).expect("Block not yet compiled.").clone(),
                    &[],
                );
            } else if let Some(Store { dest, value }) = inst_.downcast_ref::<Store>() {
                let var_name = match dest {
                    ir::IrOperand::Variable(var) => var,
                    _ => todo!(),
                };

                if variables.contains_key(var_name) {
                    let variable = variables.get(var_name).unwrap();
                    let comp = self.compile_expr(value, builder, variables)?;
                    builder.def_var(*variable, comp);
                } else {
                    let var_identifier = variables.len();
                    let variable = Variable::new(var_identifier as usize);

                    variables.insert(var_name.clone(), variable);

                    let comp = self.compile_expr(value, builder, variables)?;
                    builder.declare_var(variable, self.compile_type(&value.ty));
                    builder.def_var(variable, comp);
                }
            } else {
                println!("Unimplemented instruction: {:?}", inst);
                todo!()
            }

            //     match inst {
            //         IrInstruction::Store(var, expr) => {
            //             let variable = variables
            //                 .get(var)
            //                 .ok_or(CompileError::UndefinedVariable(var.clone()))?;
            //             let comp = self.compile_expr(expr, builder, variables)?;
            //             builder.def_var(*variable, comp);
            //         }
            //         IrInstruction::Return(expr) => {
            //             let comp = if let Some(expr) = expr {
            //                 vec![self.compile_expr(expr, builder, variables)?]
            //             } else {
            //                 vec![]
            //             };
            //             builder.ins().return_(comp.as_slice());
            //         }
            //         IrInstruction::Branch(comp, then, else_) => {
            //             let comp = self.compile_expr(comp, builder, variables)?;
            //             let then_block = blocks
            //                 .get(then)
            //                 .ok_or(CompileError::UndefinedBlock(then.clone()))?;
            //             let else_block = blocks
            //                 .get(else_)
            //                 .ok_or(CompileError::UndefinedBlock(else_.clone()))?;
            //             builder.ins().brif(comp, *then_block, &[], *else_block, &[]);
            //         }
            //         IrInstruction::Jump(block) => {
            //             let jump_block = blocks
            //                 .get(block)
            //                 .ok_or(CompileError::UndefinedBlock(block.clone()))?;
            //             builder.ins().jump(*jump_block, &[]);
            //         }
            //         IrInstruction::GetElementPtr(ptr, indices, _) => {
            //             todo!()
            //         }
            //         IrInstruction::BitCast(value, target_ty) => {
            //             // Implement BitCast
            //             let val = self.compile_expr(value, builder, variables)?;
            //             let target_type = self.compile_type(target_ty);
            //             builder.ins().bitcast(target_type, MemFlags::trusted(), val);
            //         }
            //         IrInstruction::Phi(_, _) => todo!(),
            //     }
        }
        Ok(())
    }

    fn compile_expr(
        &self,
        ir_expr: &IrExpr,
        builder: &mut FunctionBuilder,
        variables: &HashMap<String, Variable>,
    ) -> Result<Value, CompileError> {
        match &ir_expr.kind {
            IrExprKind::Value(val) => Ok(match val {
                IrValue::StrLiteral(s) => self.create_string_constant(builder, &s),
                IrValue::IntLiteral(i) => builder.ins().iconst(I32, *i),
                IrValue::FloatLiteral(f) => builder.ins().f64const(*f),
                IrValue::BoolLiteral(b) => builder.ins().iconst(types::I8, if *b { 1 } else { 0 }),
                IrValue::CharLiteral(c) => builder.ins().iconst(types::I8, *c as i64),
                IrValue::Struct(_, _) => todo!(),
            }),
            IrExprKind::Var(var) => match var {
                ir::IrOperand::Variable(var) => {
                    let variable = variables
                        .get(var)
                        .ok_or(CompileError::UndefinedVariable(var.clone()))?;
                    Ok(builder.use_var(*variable))
                }
                ir::IrOperand::Constant(_) => todo!(),
            },
            IrExprKind::UnaryOp(op, expr) => {
                let comp = self.compile_expr(expr, builder, variables)?;
                todo!()
            }
            IrExprKind::BinOp(lhs, op, rhs) => {
                let comp_lhs = self.compile_expr(lhs, builder, variables)?;
                let comp_rhs = self.compile_expr(rhs, builder, variables)?;

                todo!()
            } // IrExprKind::FnCall(func_name, args) => {
              //     let func_ref = self
              //         .module
              //         .declare_function(
              //             func_name,
              //             Linkage::Import,
              //             &self.get_function_signature(func_name)?,
              //         )
              //         .map_err(|_| CompileError::UndefinedFunction(func_name.to_string()))?;
              //     let local_callee = self.module.declare_func_in_func(func_ref, builder.func);
              //     let arg_values: Result<Vec<Value>, CompileError> = args
              //         .iter()
              //         .map(|arg| self.compile_expr(arg, builder, variables))
              //         .collect();
              //     let call = builder.ins().call(local_callee, &arg_values?);
              //     Ok(builder.inst_results(call)[0])
              // }
              // IrExprKind::Index(_, _) => todo!("Implement indexing expressions"),
              // IrExprKind::Cast(_, _) => todo!(),
              // IrExprKind::Array(_) => todo!(),
              // IrExprKind::Struct { name, fields } => todo!(),
              // IrExprKind::FieldAccess(_, _) => todo!(), // memcpy may need to be used to have an array to have initial values
        }
    }

    fn build_function(
        &self,
        func: &mut Function,
        ir_func: &IrFunction,
    ) -> Result<(), CompileError> {
        let mut func_ctx = FunctionBuilderContext::new();
        let mut builder = FunctionBuilder::new(func, &mut func_ctx);

        let mut variables = HashMap::new();
        let mut blocks = HashMap::new();

        if let Some(entry_block) = ir_func.entry_block {
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);

            self.compile_block(
                &block,
                entry_block,
                &mut builder,
                &mut variables,
                &mut blocks,
            )?;
        }

        builder.seal_all_blocks();
        builder.finalize();
        println!("{}", func.display());
        Ok(())
    }

    fn create_function(&self, ir_func: &IrFunction) -> Result<(), CompileError> {
        let mut ctx = self.module.borrow().make_context();

        ctx.func.signature.params.extend(
            ir_func
                .params
                .iter()
                .map(|p| AbiParam::new(self.compile_type(&p.ty))),
        );
        ctx.func
            .signature
            .returns
            .push(AbiParam::new(self.compile_type(&ir_func.return_type)));

        self.build_function(&mut ctx.func, ir_func)?;

        let func_id = self
            .module
            .borrow_mut()
            .declare_function(&ir_func.name, Linkage::Export, &ctx.func.signature)
            .map_err(|e| CompileError::FunctionCompilationError(e.to_string()))?;
        self.module
            .borrow_mut()
            .define_function(func_id, &mut ctx)
            .map_err(|e| CompileError::FunctionCompilationError(e.to_string()))?;
        self.module.borrow().clear_context(&mut ctx);

        Ok(())
    }

    fn compile_type(&self, ty: &IrType) -> Type {
        match ty {
            IrType::Void => types::INVALID,
            IrType::RawPointer => self.module.borrow().target_config().pointer_type(),
            IrType::Word => types::I64,
            IrType::Float(FloatPrecision::IEEE32) => types::F32,
            IrType::Float(FloatPrecision::IEEE64) => types::F64,
            IrType::Int(IntType::Signed(IntSize::Bits1)) => todo!(),
            IrType::Int(IntType::Signed(IntSize::Bits8)) => types::I8,
            IrType::Int(IntType::Signed(IntSize::Bits16)) => types::I16,
            IrType::Int(IntType::Signed(IntSize::Bits32)) => types::I32,
            IrType::Int(IntType::Signed(IntSize::Bits64)) => types::I64,
            IrType::Int(IntType::Unsigned(_)) => todo!(),
            IrType::Struct(_, _) => self.module.borrow().target_config().pointer_type(), // Implement this
            IrType::Generic(_) => todo!(),
            IrType::Function(_) => todo!(), // Implement this
            _ => {
                println!("Unsupported type: {:?}", ty);
                unreachable!("Unsupported type")
            }
        }
    }

    fn get_function_signature(&self, func_name: &str) -> Result<Signature, CompileError> {
        // Implement this method to return the correct signature for each function
        // You may need to maintain a map of function names to their signatures
        todo!("Implement get_function_signature")
    }

    fn create_string_constant(&self, builder: &mut FunctionBuilder, s: &String) -> Value {
        let mut string_data = DataDescription::new();
        string_data.define(s.clone().into_bytes().into());
        let data_id = self
            .module
            .borrow_mut()
            .declare_data(&format!("string_{}", s), Linkage::Local, true, false)
            .unwrap();
        self.module
            .borrow_mut()
            .define_data(data_id, &string_data)
            .unwrap();
        let local_id = self
            .module
            .borrow()
            .declare_data_in_func(data_id, builder.func);
        builder.ins().symbol_value(
            self.module.borrow().target_config().pointer_type(),
            local_id,
        )
    }
}

#[derive(Debug)]
pub enum CompileError {
    UndefinedVariable(String),
    UndefinedBlock(String),
    UndefinedFunction(String),
    UnsupportedOperation,
    EmissionError(cranelift_object::object::write::Error),
    FunctionCompilationError(String),
    // Add more error types as needed
}
