use std::collections::HashSet;
use std::fmt::Write;

use cranelift_codegen::Context;
use cranelift_module::{DataDescription, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use func_translator::FunctionTranslator;
use syntax::ast;
use target_lexicon::Triple;

use crate::*;
use errors::{Diagnostic, FileId, SimpleSpan};

pub struct Compiler {
    module: ObjectModule,
    builder_ctx: FunctionBuilderContext,
    fn_ctx: Context,
    fn_env: FuncEnv,
    global_vars: GlobalVars,
    function_ir: HashMap<FuncId, String>,
    mir_dump: Option<String>,
    emit_ir: bool,
    pub verbose: bool,
    file_id: FileId,
    layouts: Layouts,
}

impl Compiler {
    pub fn new(opt_level: &str, verbose: bool, emit_ir: bool, file_id: FileId) -> Self {
        let module = Self::init_module(opt_level);
        if verbose {
            println!("\nModule is initialized with optimization level of: {opt_level}");
        }
        let fn_ctx = module.make_context();
        let layouts = Layouts::new(module.target_config().pointer_type());
        Self {
            module,
            builder_ctx: FunctionBuilderContext::new(),
            fn_ctx,
            fn_env: Default::default(),
            global_vars: Default::default(),
            function_ir: HashMap::new(),
            mir_dump: None,
            emit_ir,
            verbose,
            file_id,
            layouts,
        }
    }

    pub fn emit_mir(&self) -> Option<&str> {
        self.mir_dump.as_deref()
    }

    pub fn emit_ir(&self) -> String {
        let mut result = String::new();
        for (func_id, func) in self.module.declarations().get_functions() {
            let name = func.name.as_deref().unwrap();
            if let Some(ir) = self.function_ir.get(&func_id) {
                let _ = writeln!(result, "Function {name} IR:\n{ir}\n");
            } else {
                let _ = writeln!(result, "Function {name} (IR not available)\n");
            }
        }
        result
    }

    fn init_module(opt_level: &str) -> ObjectModule {
        let triple = Triple::host();
        let mut flag_builder = settings::builder();
        flag_builder.set("use_colocated_libcalls", "false").unwrap();
        flag_builder.set("is_pic", "true").unwrap();
        flag_builder.set("opt_level", opt_level).unwrap();

        let isa_builder = cranelift_codegen::isa::lookup(triple).unwrap();
        let isa = isa_builder
            .finish(settings::Flags::new(flag_builder))
            .unwrap();

        let builder =
            ObjectBuilder::new(isa, "", cranelift_module::default_libcall_names()).unwrap();
        ObjectModule::new(builder)
    }

    fn register_global(
        &mut self,
        (name, ty): &(Symbol, ty::Type),
        store: &TypeStorage,
    ) -> Result<(), Diagnostic> {
        if self.global_vars.contains_key(name) {
            return Err(unsupported(
                ty.span,
                format!("Global shadowing is unsupported: {name}"),
            ));
        }
        let layout = self.layouts.value(ty, store)?;
        let data_id = self
            .module
            .declare_data(
                &format!(".Lvar_{}", name.as_str()),
                Linkage::Local,
                true,
                false,
            )
            .map_err(module_error(ty.span))?;

        let mut data_ctx = DataDescription::new();
        data_ctx.set_align(layout.align.into());
        data_ctx.define_zeroinit(layout.size as usize);
        self.module
            .define_data(data_id, &data_ctx)
            .map_err(module_error(ty.span))?;

        self.global_vars.insert(*name, data_id);
        Ok(())
    }

    pub fn compile_ir(&mut self, program: &ir::Program, emit_mir: bool) -> Result<(), Diagnostic> {
        if emit_mir {
            self.mir_dump = Some(program.to_string());
        }
        let store = &program.store;
        // Functions whose address is taken (callable handles / closure bodies / destructors)
        // must use the uniform indirect ABI so `call_indirect` always agrees.
        let address_taken = collect_address_taken(program);

        for proto in &program.prototypes {
            let linkage = if proto.is_extern {
                Linkage::Import
            } else {
                Linkage::Local
            };
            self.declare_function(proto, linkage, false, store)?;
        }
        for global in &program.globals {
            self.register_global(global, store)?;
        }
        let mut funcs = Vec::with_capacity(program.functions.len());
        for func in &program.functions {
            let linkage = if func.prototype.is_extern {
                Linkage::Export
            } else {
                Linkage::Local
            };
            let allow_internal_abi = !func.prototype.is_extern
                && func.prototype.name.as_str() != "main"
                && !address_taken.contains(&func.prototype.name);
            let (func_id, sig) =
                self.declare_function(&func.prototype, linkage, allow_internal_abi, store)?;
            funcs.push((func, func_id, sig));
        }
        for (func, func_id, sig) in funcs {
            self.define_function(func, func_id, sig, store)?;
        }
        Ok(())
    }

    pub fn output(self) -> Result<Vec<u8>, Diagnostic> {
        self.module.finish().emit().map_err(|e| {
            Diagnostic::error(
                SimpleSpan::new(0, 0, self.file_id),
                format!("Emission error: {e}"),
            )
        })
    }

    fn build_internal_abi(
        &mut self,
        proto: &ast::Prototype,
        store: &TypeStorage,
    ) -> Result<InternalAbi, Diagnostic> {
        let result_layout = self.layouts.get(&proto.ty, store)?;
        let result = small_aggregate_chunks(&result_layout);
        let mut params = Vec::with_capacity(proto.params.len());
        let mut scalar_mut_params = Vec::new();
        for (index, param) in proto.params.iter().enumerate() {
            let layout = self.layouts.value(&param.ty, store)?;
            if param.mode == ast::ParamMode::Mutate {
                if let Some(ty) = layout.scalar {
                    scalar_mut_params.push((index, ty));
                }
                params.push(None);
            } else {
                params.push(small_aggregate_chunks(&layout));
            }
        }
        Ok(InternalAbi {
            result,
            params,
            scalar_mut_params,
        })
    }

    fn declare_function(
        &mut self,
        prototype: &ast::Prototype,
        linkage: Linkage,
        allow_internal_abi: bool,
        store: &TypeStorage,
    ) -> Result<(FuncId, Signature), Diagnostic> {
        let foreign = if prototype.is_extern {
            ffi::ForeignAbi::for_prototype(prototype, &mut self.layouts, store)?
        } else {
            None
        };
        let internal = if allow_internal_abi {
            let abi = self.build_internal_abi(prototype, store)?;
            if abi.result.is_some()
                || abi.params.iter().any(Option::is_some)
                || !abi.scalar_mut_params.is_empty()
            {
                Some(abi)
            } else {
                None
            }
        } else {
            None
        };
        let sig =
            self.translate_signature(prototype, foreign.as_ref(), internal.as_ref(), store)?;

        let func_id = self
            .module
            .declare_function(prototype.name.as_str(), linkage, &sig)
            .map_err(module_error(prototype.ty.span))?;

        self.fn_env.ids.insert(prototype.name, func_id);
        if let Some(foreign) = foreign {
            self.fn_env.foreign.insert(prototype.name, foreign);
        }
        if let Some(internal) = internal {
            self.fn_env.internal.insert(prototype.name, internal);
        }

        Ok((func_id, sig))
    }

    fn define_function(
        &mut self,
        func: &ir::Function,
        func_id: FuncId,
        sig: Signature,
        store: &TypeStorage,
    ) -> Result<(), Diagnostic> {
        self.fn_ctx.func.signature = sig;

        let builder = FunctionBuilder::new(&mut self.fn_ctx.func, &mut self.builder_ctx);
        FunctionTranslator::new(
            &mut self.module,
            builder,
            &self.fn_env,
            &self.global_vars,
            store,
            &mut self.layouts,
        )
        .translate_func(func)?;

        if self.emit_ir {
            self.function_ir
                .insert(func_id, self.fn_ctx.func.display().to_string());
        }

        self.module
            .define_function(func_id, &mut self.fn_ctx)
            .map_err(module_error(func.prototype.ty.span))?;
        self.module.clear_context(&mut self.fn_ctx);
        Ok(())
    }

    fn translate_signature(
        &mut self,
        proto: &ast::Prototype,
        foreign: Option<&ffi::ForeignAbi>,
        internal: Option<&InternalAbi>,
        store: &TypeStorage,
    ) -> Result<Signature, Diagnostic> {
        let mut sig = self.module.make_signature();
        let ptr = self.module.target_config().pointer_type();
        let result = self.layouts.get(&proto.ty, store)?;

        if let Some(aggregate) = foreign.and_then(|abi| abi.result.as_ref()) {
            sig.returns
                .extend(aggregate.lanes.iter().map(|lane| AbiParam::new(lane.ty)));
        } else if let Some(small) = internal.and_then(|abi| abi.result.as_ref()) {
            sig.returns
                .extend(small.chunks.iter().map(|&(_, ty)| AbiParam::new(ty)));
        } else if result.indirect() {
            sig.params.push(AbiParam::new(ptr));
        } else if let Some(ty) = result.scalar {
            sig.returns.push(AbiParam::new(ty));
        }

        for (index, param) in proto.params.iter().enumerate() {
            if let Some(aggregate) = foreign.and_then(|abi| abi.params[index].as_ref()) {
                sig.params
                    .extend(aggregate.lanes.iter().map(|lane| AbiParam::new(lane.ty)));
                continue;
            }
            if let Some(small) = internal.and_then(|abi| abi.params[index].as_ref()) {
                sig.params
                    .extend(small.chunks.iter().map(|&(_, ty)| AbiParam::new(ty)));
                continue;
            }
            let layout = self.layouts.value(&param.ty, store)?;
            let abi = if param.mode == ast::ParamMode::Mutate {
                if internal
                    .is_some_and(|abi| abi.scalar_mut_params.iter().any(|&(i, _)| i == index))
                {
                    layout.scalar.unwrap()
                } else {
                    ptr
                }
            } else {
                layout.scalar.unwrap_or(ptr)
            };
            sig.params.push(AbiParam::new(abi));
        }

        if let Some(internal) = internal {
            for &(_, ty) in &internal.scalar_mut_params {
                sig.returns.push(AbiParam::new(ty));
            }
        }
        Ok(sig)
    }
}

fn collect_address_taken(program: &ir::Program) -> HashSet<Symbol> {
    let mut taken = HashSet::new();
    for func in &program.functions {
        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    ir::Inst::MakeFnVal { func, .. } => {
                        taken.insert(*func);
                    }
                    ir::Inst::MakeClosure {
                        func, destructor, ..
                    } => {
                        taken.insert(*func);
                        taken.insert(*destructor);
                    }
                    _ => {}
                }
            }
        }
    }
    taken
}
