use syntax::ast::{self, Stmt, StmtKind};
use syntax::type_provider::TypeStorage;

use crate::func_transform::func_transform;
use crate::global_builder::{GlobalBuilder, IrGlobalVarWrapper, IrPrototype, IrType};
use crate::ir::Ir;
use errors::{FileId, IRError, Located, SimpleSpan};

pub fn transform(
    ast: &[Stmt],
    file_id: FileId,
    type_storage: &TypeStorage,
) -> Result<GlobalBuilder<Ir>, Located<IRError>> {
    let transformer = Transformer::new(file_id, type_storage);
    let global_builder = transformer.transform(ast)?;
    Ok(global_builder)
}

pub struct Transformer<'a> {
    global_builder: GlobalBuilder<Ir>,
    file_id: FileId,
    type_store: &'a TypeStorage,
}

impl<'a> Transformer<'a> {
    pub fn new(file_id: FileId, type_store: &'a TypeStorage) -> Self {
        Transformer {
            global_builder: GlobalBuilder::new(file_id),
            file_id,
            type_store,
        }
    }

    pub fn transform(mut self, ast: &[Stmt]) -> Result<GlobalBuilder<Ir>, Located<IRError>> {
        for stmt in ast.iter().cloned() {
            self.transform_stmt(stmt)?;
        }

        Ok(self.global_builder)
    }

    fn transform_stmt(&mut self, stmt: Stmt) -> Result<(), Located<IRError>> {
        match stmt.kind {
            StmtKind::Fn(ref f) => {
                let f = f.borrow();
                let fn_name = self
                    .global_builder
                    .create_function(self.transform_prototype(f.prototype.clone())?);

                self.global_builder.switch_to_function(fn_name);

                let builder = self.global_builder.get_current_builder()?;

                func_transform(builder, &f.body, self.type_store)?;
                self.global_builder.seal_function(fn_name)?;

                Ok(())
            }
            StmtKind::Prototype(prototype) => {
                self.global_builder
                    .create_function(self.transform_prototype(prototype.borrow().clone())?);
                Ok(())
            }
            StmtKind::ExternBlock(block) => {
                for b in block {
                    self.transform_stmt(b)?;
                }
                Ok(())
            }
            StmtKind::Struct(_) | StmtKind::Type(..) => {
                // These are type declarations and do not generate IR directly.
                // They are handled by the semantic analyzer.
                Ok(())
            }
            StmtKind::Else(body) => {
                for stmt in body {
                    self.transform_stmt(stmt)?;
                }
                Ok(())
            }
            StmtKind::GlobalDecl(global_decl) => {
                self.global_builder
                    .declare_global_var(IrGlobalVarWrapper::from_global(
                        global_decl,
                        self.type_store,
                    ));
                Ok(())
            }
            i => Err(Located::new(
                IRError::InvalidIR {
                    message: format!("this code should've been removed in semantics: {}", i),
                },
                SimpleSpan::new(0, 0, self.file_id),
            )),
        }
    }

    fn transform_prototype(
        &self,
        prototype: ast::Prototype,
    ) -> Result<IrPrototype, Located<IRError>> {
        Ok(IrPrototype {
            name: prototype.name,
            args: prototype
                .args
                .iter()
                .map(|(s, t)| {
                    (
                        *s,
                        IrType::from_type(t.get_kind(self.type_store), self.type_store),
                    )
                })
                .collect(),
            ty: IrType::from_type(prototype.ty.get_kind(self.type_store), self.type_store),
            is_pub: prototype.is_pub,
            is_extern: prototype.is_extern,
        })
    }
}
