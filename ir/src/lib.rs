//! Mid-end typed CFG IR, verifier, lowering, and optimization pipeline.
pub mod cfg;
pub mod lower;
pub mod mir;
pub mod opt;
pub mod verify;

use errors::{Diagnostic, FileId};
use syntax::ast::Stmt;

pub use lower::lower_program;
pub use mir::*;
pub use opt::OptLevel;
pub mod ty {
    pub use syntax::ty::*;
}
pub use syntax::{
    ast::{Literal, ParamMode, Prototype, UnaryOp},
    type_provider::TypeStorage,
};
pub use verify::{verify_function, verify_program};

/// Lower post-`lambda_lift` AST to verified, optimized MIR.
pub fn build(
    ast: Vec<Stmt>,
    file_id: FileId,
    store: TypeStorage,
    opt_level: OptLevel,
) -> Result<Program, Diagnostic> {
    let mut program = lower_program(ast, file_id, store)?;
    verify_program(&program)?;
    opt::optimize(&mut program, opt_level);
    verify_program(&program)?;
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use errors::SimpleSpan;
    use symbols::interner::Symbol;
    use syntax::{
        ast::{Literal, Param, ParamMode, Prototype},
        ty::{BufferOp, BuiltinType, Type, TypeKind},
    };

    fn dummy_span() -> SimpleSpan {
        SimpleSpan::dummy(FileId::new("<ir-test>"))
    }

    fn make_proto(name: &str, params: Vec<Param>, ret: Type) -> Prototype {
        Prototype {
            name: Symbol::intern(name),
            generic_params: None,
            params,
            ty: ret,
            is_pub: false,
            is_extern: false,
            is_static: true,
        }
    }

    #[test]
    fn const_fold_eliminates_needs_drop_and_dead_branch() {
        let span = dummy_span();
        let mut store = TypeStorage::new();
        let i64_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Int(64))), span);
        let bool_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Bool)), span);

        let func = Function {
            prototype: make_proto("main", vec![], i64_ty),
            params: vec![],
            locals: vec![
                LocalDecl {
                    name: Symbol::intern("nd"),
                    ty: bool_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("res"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
            ],
            blocks: vec![
                Block {
                    insts: vec![Inst::BufferOp {
                        dst: Some(LocalId(0)),
                        op: BufferOp::NeedsDrop,
                        elem_ty: i64_ty,
                        args: vec![],
                        checked: true,
                        span,
                    }],
                    term: Terminator::Branch {
                        cond: Operand::Local(LocalId(0)),
                        then_bb: BlockId(1),
                        else_bb: BlockId(2),
                    },
                },
                Block {
                    insts: vec![Inst::Assign {
                        dst: LocalId(1),
                        src: Operand::Const(Literal::Int(999), i64_ty),
                        snapshot: false,
                    }],
                    term: Terminator::Return(Some(Operand::Local(LocalId(1)))),
                },
                Block {
                    insts: vec![Inst::Assign {
                        dst: LocalId(1),
                        src: Operand::Const(Literal::Int(42), i64_ty),
                        snapshot: false,
                    }],
                    term: Terminator::Return(Some(Operand::Local(LocalId(1)))),
                },
            ],
            is_stdlib: false,
        };
        let mut program = Program {
            globals: vec![],
            prototypes: vec![],
            functions: vec![func],
            file_id: span.file_id,
            store,
        };
        opt::optimize(&mut program, OptLevel::Speed);
        verify_program(&program).unwrap();
        assert_eq!(program.functions[0].blocks.len(), 1);
        assert!(matches!(
            program.functions[0].blocks[0].term,
            Terminator::Return(Some(Operand::Const(Literal::Int(42), _)))
        ));
    }

    #[test]
    fn rc_pass_folds_is_unique_and_cancels_retain_release() {
        let span = dummy_span();
        let mut store = TypeStorage::new();
        let ptr_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::RawPointer)), span);
        let i64_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Int(64))), span);
        let bool_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Bool)), span);

        let func = Function {
            prototype: make_proto("main", vec![], bool_ty),
            params: vec![],
            locals: vec![
                LocalDecl {
                    name: Symbol::intern("p"),
                    ty: ptr_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("u"),
                    ty: bool_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("freed"),
                    ty: bool_ty,
                    mutable: false,
                    param_mode: None,
                },
            ],
            blocks: vec![Block {
                insts: vec![
                    Inst::BufferOp {
                        dst: Some(LocalId(0)),
                        op: BufferOp::Allocate,
                        elem_ty: i64_ty,
                        args: vec![Operand::Const(Literal::Int(4), i64_ty)],
                        checked: true,
                        span,
                    },
                    Inst::BufferOp {
                        dst: Some(LocalId(1)),
                        op: BufferOp::IsUnique,
                        elem_ty: i64_ty,
                        args: vec![Operand::Local(LocalId(0))],
                        checked: true,
                        span,
                    },
                    Inst::BufferOp {
                        dst: None,
                        op: BufferOp::Retain,
                        elem_ty: i64_ty,
                        args: vec![Operand::Local(LocalId(0))],
                        checked: true,
                        span,
                    },
                    Inst::BufferOp {
                        dst: Some(LocalId(2)),
                        op: BufferOp::Release,
                        elem_ty: i64_ty,
                        args: vec![Operand::Local(LocalId(0))],
                        checked: true,
                        span,
                    },
                ],
                term: Terminator::Return(Some(Operand::Local(LocalId(2)))),
            }],
            is_stdlib: false,
        };
        let mut program = Program {
            globals: vec![],
            prototypes: vec![],
            functions: vec![func],
            file_id: span.file_id,
            store,
        };
        opt::rc::run(&mut program, OptLevel::Speed);
        opt::const_fold::run(&mut program);
        verify_program(&program).unwrap();
        // Retain+Release cancelled -> Return(Const(Bool(false))), and IsUnique folded + dead-code eliminated!
        assert!(matches!(
            program.functions[0].blocks[0].term,
            Terminator::Return(Some(Operand::Const(Literal::Bool(false), _)))
        ));
        assert!(!program.functions[0].blocks[0].insts.iter().any(|inst| {
            matches!(
                inst,
                Inst::BufferOp {
                    op: BufferOp::IsUnique | BufferOp::Retain | BufferOp::Release,
                    ..
                }
            )
        }));
    }

    #[test]
    fn inline_supports_mutate_params_and_prunes_inlined_callee() {
        let span = dummy_span();
        let mut store = TypeStorage::new();
        let i64_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Int(64))), span);
        let nil_ty = store.nil(span);

        let inc_fn = Function {
            prototype: make_proto(
                "inc",
                vec![Param {
                    name: Symbol::intern("x"),
                    ty: i64_ty,
                    mode: ParamMode::Mutate,
                }],
                nil_ty,
            ),
            params: vec![LocalId(0)],
            locals: vec![
                LocalDecl {
                    name: Symbol::intern("x"),
                    ty: i64_ty,
                    mutable: true,
                    param_mode: Some(ParamMode::Mutate),
                },
                LocalDecl {
                    name: Symbol::intern("next"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
            ],
            blocks: vec![Block {
                insts: vec![
                    Inst::Intrinsic {
                        dst: Some(LocalId(1)),
                        op: Intrinsic::IntAdd,
                        args: vec![
                            Operand::Local(LocalId(0)),
                            Operand::Const(Literal::Int(1), i64_ty),
                        ],
                        ret_ty: i64_ty,
                        span,
                    },
                    Inst::WritePlace {
                        dst: Place::local(LocalId(0), i64_ty, span),
                        src: Operand::Local(LocalId(1)),
                    },
                ],
                term: Terminator::Return(None),
            }],
            is_stdlib: true,
        };

        let main_fn = Function {
            prototype: make_proto("main", vec![], i64_ty),
            params: vec![],
            locals: vec![LocalDecl {
                name: Symbol::intern("n"),
                ty: i64_ty,
                mutable: true,
                param_mode: None,
            }],
            blocks: vec![Block {
                insts: vec![
                    Inst::Assign {
                        dst: LocalId(0),
                        src: Operand::Const(Literal::Int(41), i64_ty),
                        snapshot: false,
                    },
                    Inst::Call {
                        dst: None,
                        callee: Symbol::intern("inc"),
                        args: vec![CallArg::Mut(Place::local(LocalId(0), i64_ty, span))],
                        ret_ty: nil_ty,
                        span,
                    },
                ],
                term: Terminator::Return(Some(Operand::Local(LocalId(0)))),
            }],
            is_stdlib: false,
        };

        let mut program = Program {
            globals: vec![],
            prototypes: vec![],
            functions: vec![inc_fn, main_fn],
            file_id: span.file_id,
            store,
        };
        opt::optimize(&mut program, OptLevel::Speed);
        verify_program(&program).unwrap();
        assert_eq!(program.functions.len(), 1);
        assert_eq!(program.functions[0].prototype.name.as_str(), "main");
        assert!(
            !program.functions[0]
                .blocks
                .iter()
                .any(|b| b.insts.iter().any(|i| matches!(i, Inst::Call { .. })))
        );
    }

    #[test]
    fn licm_and_gvn_hoist_and_deduplicate_pure_work() {
        let span = dummy_span();
        let mut store = TypeStorage::new();
        let i64_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Int(64))), span);
        let bool_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Bool)), span);

        // bb0: i = 0; jmp bb1
        // bb1 (loop): inv = a + b; dup = b + a; i = i + 1; cond = i < inv; br cond ? bb1 : bb2
        // bb2: ret dup
        let func = Function {
            prototype: make_proto(
                "main",
                vec![
                    Param {
                        name: Symbol::intern("a"),
                        ty: i64_ty,
                        mode: ParamMode::Borrow,
                    },
                    Param {
                        name: Symbol::intern("b"),
                        ty: i64_ty,
                        mode: ParamMode::Borrow,
                    },
                ],
                i64_ty,
            ),
            params: vec![LocalId(0), LocalId(1)],
            locals: vec![
                LocalDecl {
                    name: Symbol::intern("a"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: Some(ParamMode::Borrow),
                },
                LocalDecl {
                    name: Symbol::intern("b"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: Some(ParamMode::Borrow),
                },
                LocalDecl {
                    name: Symbol::intern("i"),
                    ty: i64_ty,
                    mutable: true,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("inv"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("dup"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("cond"),
                    ty: bool_ty,
                    mutable: false,
                    param_mode: None,
                },
            ],
            blocks: vec![
                Block {
                    insts: vec![Inst::Assign {
                        dst: LocalId(2),
                        src: Operand::Const(Literal::Int(0), i64_ty),
                        snapshot: false,
                    }],
                    term: Terminator::Jump(BlockId(1)),
                },
                Block {
                    insts: vec![
                        Inst::Intrinsic {
                            dst: Some(LocalId(3)),
                            op: Intrinsic::IntAdd,
                            args: vec![Operand::Local(LocalId(0)), Operand::Local(LocalId(1))],
                            ret_ty: i64_ty,
                            span,
                        },
                        Inst::Intrinsic {
                            dst: Some(LocalId(4)),
                            op: Intrinsic::IntAdd,
                            args: vec![Operand::Local(LocalId(1)), Operand::Local(LocalId(0))],
                            ret_ty: i64_ty,
                            span,
                        },
                        Inst::Intrinsic {
                            dst: Some(LocalId(2)),
                            op: Intrinsic::IntAdd,
                            args: vec![
                                Operand::Local(LocalId(2)),
                                Operand::Const(Literal::Int(1), i64_ty),
                            ],
                            ret_ty: i64_ty,
                            span,
                        },
                        Inst::Intrinsic {
                            dst: Some(LocalId(5)),
                            op: Intrinsic::IntLt,
                            args: vec![Operand::Local(LocalId(2)), Operand::Local(LocalId(3))],
                            ret_ty: bool_ty,
                            span,
                        },
                    ],
                    term: Terminator::Branch {
                        cond: Operand::Local(LocalId(5)),
                        then_bb: BlockId(1),
                        else_bb: BlockId(2),
                    },
                },
                Block {
                    insts: vec![],
                    term: Terminator::Return(Some(Operand::Local(LocalId(4)))),
                },
            ],
            is_stdlib: false,
        };

        let mut program = Program {
            globals: vec![],
            prototypes: vec![],
            functions: vec![func],
            file_id: span.file_id,
            store,
        };
        assert!(opt::licm::run(&mut program));
        assert!(opt::gvn::run(&mut program));
        opt::const_fold::run(&mut program);
        verify_program(&program).unwrap();

        // Both `a + b` and `b + a` were hoisted into bb0 and deduplicated to a single IntAdd.
        let bb0_adds = program.functions[0].blocks[0]
            .insts
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Inst::Intrinsic {
                        op: Intrinsic::IntAdd,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(bb0_adds, 1);
        // Loop block bb1 only has `i = i + 1` (1 IntAdd) and `i < inv`.
        let bb1_adds = program.functions[0].blocks[1]
            .insts
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Inst::Intrinsic {
                        op: Intrinsic::IntAdd,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(bb1_adds, 1);
    }

    #[test]
    fn rc_elides_last_use_closure_copy_and_drop() {
        let span = dummy_span();
        let mut store = TypeStorage::new();
        let nil_ty = store.nil(span);
        let callable_ty = Type::new(store.add(TypeKind::Callable(vec![], nil_ty.get_id())), span);

        let func = Function {
            prototype: make_proto("main", vec![], callable_ty),
            params: vec![],
            locals: vec![
                LocalDecl {
                    name: Symbol::intern("c1"),
                    ty: callable_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("c2"),
                    ty: callable_ty,
                    mutable: false,
                    param_mode: None,
                },
            ],
            blocks: vec![Block {
                insts: vec![
                    Inst::MakeFnVal {
                        dst: LocalId(0),
                        func: Symbol::intern("helper"),
                        ty: callable_ty,
                        span,
                    },
                    Inst::CopyValue {
                        dst: LocalId(1),
                        src: Operand::Local(LocalId(0)),
                        ty: callable_ty,
                    },
                    Inst::DropClosure {
                        value: Operand::Local(LocalId(0)),
                        span,
                    },
                ],
                term: Terminator::Return(Some(Operand::Local(LocalId(1)))),
            }],
            is_stdlib: false,
        };
        let mut program = Program {
            globals: vec![],
            prototypes: vec![],
            functions: vec![func],
            file_id: span.file_id,
            store,
        };
        assert!(opt::rc::run(&mut program, OptLevel::Speed));
        verify_program(&program).unwrap();
        assert!(
            !program.functions[0].blocks[0]
                .insts
                .iter()
                .any(|i| matches!(i, Inst::CopyValue { .. } | Inst::DropClosure { .. }))
        );
    }
}
