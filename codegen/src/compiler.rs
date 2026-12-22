use cranelift_codegen::Context;
use cranelift_module::DataDescription;
use cranelift_module::Linkage;
use cranelift_module::Module;
use cranelift_object::ObjectBuilder;
use cranelift_object::ObjectModule;
use func_translator::FunctionTranslator;
use std::rc::Rc;
use syntax::ast;
use target_lexicon::Triple;

use crate::*;
use errors::{CodegenError, FileId, Located, SimpleSpan};

pub struct Compiler {
    module: ObjectModule,
    builder_ctx: FunctionBuilderContext,
    fn_ctx: Context,
    fn_env: FuncEnv,
    global_vars: GlobalVars,
    function_ir: HashMap<FuncId, String>,
    pub verbose: bool,
    file_id: FileId,
    store: TypeStorage,
    layouts: Layouts,
}

fn module_error(
    span: SimpleSpan,
) -> impl FnOnce(cranelift_module::ModuleError) -> Located<CodegenError> {
    move |error| {
        Located::new(
            CodegenError::UnsupportedOperation {
                message: error.to_string(),
            },
            span,
        )
    }
}

impl Compiler {
    pub fn new(opt_level: &str, verbose: bool, file_id: FileId, store: TypeStorage) -> Self {
        let module = Self::init_module(opt_level).expect("Failed to initialize module");

        if verbose {
            println!(
                "\nModule is initialized with optimization level of: {}",
                opt_level
            );
        }

        let fn_ctx = module.make_context();
        Self {
            module,
            builder_ctx: FunctionBuilderContext::new(),
            fn_ctx,
            fn_env: Default::default(),
            global_vars: Default::default(),
            function_ir: HashMap::new(),

            verbose,
            file_id,
            store,
            layouts: Layouts::default(),
        }
    }

    pub fn emit_ir(&self) -> String {
        let mut result = String::new();
        for (func_id, func) in self.module.declarations().get_functions() {
            if let Some(ir) = self.function_ir.get(&func_id) {
                result.push_str(&format!("Function {} IR:\n", func.name.clone().unwrap()));
                result.push_str(ir);
                result.push_str("\n\n");
            } else {
                result.push_str(&format!(
                    "Function {} (IR not available)\n\n",
                    func.name.clone().unwrap()
                ));
            }
        }

        result
    }

    fn init_module(opt_level: &str) -> Result<ObjectModule, Located<CodegenError>> {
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
        Ok(ObjectModule::new(builder))
    }

    pub fn register_prototypes(
        &mut self,
        protos: &[ast::Prototype],
    ) -> Result<(), Located<CodegenError>> {
        for proto in protos {
            let linkage = if proto.is_extern {
                Linkage::Import
            } else {
                Linkage::Local
            };
            self.declare_function(proto, linkage)?;
        }

        Ok(())
    }

    pub fn register_globals(
        &mut self,
        globals: &[ast::GlobalDecl],
    ) -> Result<(), Located<CodegenError>> {
        for (name, ty) in globals {
            if self.global_vars.contains_key(name) {
                return Err(Located::new(
                    CodegenError::UnsupportedOperation {
                        message: format!("Global shadowing is unsupported: {name}"),
                    },
                    ty.span,
                ));
            }
            let layout = self.layouts.value(ty, &self.store)?;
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
        }

        Ok(())
    }

    fn extract_declarations(
        &self,
        ast: Vec<ast::Stmt>,
    ) -> (
        Vec<ast::Prototype>,
        Vec<ast::Function>,
        Vec<ast::GlobalDecl>,
    ) {
        ast.into_iter()
            .fold((vec![], vec![], vec![]), |(mut p, mut f, mut g), stmt| {
                match stmt.kind {
                    ast::StmtKind::Prototype(proto) => {
                        p.push(Rc::try_unwrap(proto).unwrap().into_inner())
                    }
                    ast::StmtKind::Fn(func) => f.push(Rc::try_unwrap(func).unwrap().into_inner()),
                    ast::StmtKind::GlobalDecl(global) => g.push(global),
                    _ => unreachable!(),
                }
                (p, f, g)
            })
    }

    pub fn compile(&mut self, ast: Vec<ast::Stmt>) -> Result<(), Located<CodegenError>> {
        let (prototypes, funcs, globals) = self.extract_declarations(ast);

        self.register_prototypes(&prototypes)?;
        self.register_globals(&globals)?;

        let mut func_info = Vec::with_capacity(funcs.len());

        /*
        Functions can be compiled in any order - at this level at least.
        Useful as they may be moved during in sematic processing.
        In future optimize this for all levels.
         */

        for func in funcs.iter() {
            let linkage = if func.prototype.is_extern {
                Linkage::Export
            } else {
                Linkage::Local
            };

            let sig = self.declare_function(&func.prototype, linkage)?;
            func_info.push((func, sig));
        }

        for (func, sig) in func_info {
            self.define_function(func, sig)?;
        }

        Ok(())
    }

    pub fn output(self) -> Result<Vec<u8>, Located<CodegenError>> {
        let finished_object = self.module.finish();
        finished_object.emit().map_err(|e| {
            Located::new(
                CodegenError::EmissionError {
                    message: e.to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            )
        })
    }

    fn declare_function(
        &mut self,
        prototype: &ast::Prototype,
        linkage: Linkage,
    ) -> Result<Signature, Located<CodegenError>> {
        let foreign = if prototype.is_extern {
            ffi::ForeignAbi::for_prototype(prototype, &mut self.layouts, &self.store)?
        } else {
            None
        };
        let sig = self.translate_signature(prototype, foreign.as_ref())?;

        let func_id = self
            .module
            .declare_function(prototype.name.as_str(), linkage, &sig)
            .map_err(module_error(prototype.ty.span))?;

        self.fn_env.ids.insert(prototype.name, func_id);
        if let Some(foreign) = foreign {
            self.fn_env.foreign.insert(prototype.name, foreign);
        }

        Ok(sig)
    }

    fn define_function(
        &mut self,
        func: &ast::Function,
        sig: Signature,
    ) -> Result<(), Located<CodegenError>> {
        self.fn_ctx.func.signature = sig;

        let builder = FunctionBuilder::new(&mut self.fn_ctx.func, &mut self.builder_ctx);
        let translator = FunctionTranslator::new(
            &mut self.module,
            builder,
            &self.fn_env,
            &self.global_vars,
            &self.store,
            &mut self.layouts,
            self.file_id,
        );
        translator.translate_func(func)?;

        let func_id = self.fn_env.ids.get(&func.prototype.name).ok_or_else(|| {
            Located::new(
                CodegenError::UndefinedFunction {
                    name: func.prototype.name.to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            )
        })?;

        let ir = self.fn_ctx.func.display().to_string();
        self.function_ir.insert(*func_id, ir);

        self.module
            .define_function(*func_id, &mut self.fn_ctx)
            .map_err(module_error(func.prototype.ty.span))?;
        self.module.clear_context(&mut self.fn_ctx);

        Ok(())
    }

    fn translate_signature(
        &mut self,
        proto: &ast::Prototype,
        foreign: Option<&ffi::ForeignAbi>,
    ) -> Result<Signature, Located<CodegenError>> {
        let mut sig = self.module.make_signature();
        let ptr = self.module.target_config().pointer_type();
        let result = self.layouts.get(&proto.ty, &self.store)?;
        // The caller owns the destination for an internal aggregate return.
        if let Some(aggregate) = foreign.and_then(|abi| abi.result.as_ref()) {
            sig.returns
                .extend(aggregate.lanes.iter().map(|lane| AbiParam::new(lane.ty)));
        } else if result.indirect() {
            sig.params.push(AbiParam::new(ptr));
        } else if let Some(ty) = result.scalar {
            sig.returns.push(AbiParam::new(ty));
        }
        for (index, ((_, ty), mode)) in proto.args.iter().zip(&proto.modes).enumerate() {
            if let Some(aggregate) = foreign.and_then(|abi| abi.params[index].as_ref()) {
                sig.params
                    .extend(aggregate.lanes.iter().map(|lane| AbiParam::new(lane.ty)));
                continue;
            }
            let layout = self.layouts.value(ty, &self.store)?;
            let param = if *mode == ast::ParamMode::Mutate {
                ptr
            } else {
                layout.scalar.unwrap_or(ptr)
            };
            sig.params.push(AbiParam::new(param));
        }
        Ok(sig)
    }
}
