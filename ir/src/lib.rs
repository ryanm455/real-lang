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

/// Lower post-`lambda_lift` AST to verified MIR without running optimization passes.
pub fn build_reference(
    ast: Vec<Stmt>,
    file_id: FileId,
    store: TypeStorage,
) -> Result<Program, Diagnostic> {
    let program = lower_program(ast, file_id, store)?;
    verify_program(&program)?;
    Ok(program)
}

/// Lower post-`lambda_lift` AST to verified, optimized MIR.
pub fn build(
    ast: Vec<Stmt>,
    file_id: FileId,
    store: TypeStorage,
    opt_level: OptLevel,
) -> Result<Program, Diagnostic> {
    let mut program = build_reference(ast, file_id, store)?;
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

    #[test]
    fn promote_main_globals_promotes_only_main_locals_and_clears_safe_snapshots() {
        let span = dummy_span();
        let mut store = TypeStorage::new();
        let i64_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Int(64))), span);
        let nil_ty = store.nil(span);

        let local_g = Symbol::intern("g_local");
        let shared_g = Symbol::intern("g_shared");
        let uninit_g = Symbol::intern("g_uninit");

        let helper = Function {
            prototype: make_proto(
                "helper",
                vec![Param {
                    name: Symbol::intern("x"),
                    ty: i64_ty,
                    mode: ParamMode::Borrow,
                }],
                i64_ty,
            ),
            params: vec![LocalId(0)],
            locals: vec![
                LocalDecl {
                    name: Symbol::intern("x"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: Some(ParamMode::Borrow),
                },
                LocalDecl {
                    name: Symbol::intern("res"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
            ],
            blocks: vec![Block {
                insts: vec![Inst::Intrinsic {
                    dst: Some(LocalId(1)),
                    op: Intrinsic::IntAdd,
                    args: vec![
                        Operand::Local(LocalId(0)),
                        Operand::Global(shared_g, i64_ty),
                    ],
                    ret_ty: i64_ty,
                    span,
                }],
                term: Terminator::Return(Some(Operand::Local(LocalId(1)))),
            }],
            is_stdlib: false,
        };

        let mut_callee = Function {
            prototype: make_proto(
                "take_both",
                vec![
                    Param {
                        name: Symbol::intern("a"),
                        ty: i64_ty,
                        mode: ParamMode::Borrow,
                    },
                    Param {
                        name: Symbol::intern("b"),
                        ty: i64_ty,
                        mode: ParamMode::Mutate,
                    },
                ],
                nil_ty,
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
                    mutable: true,
                    param_mode: Some(ParamMode::Mutate),
                },
            ],
            blocks: vec![Block {
                insts: vec![],
                term: Terminator::Return(None),
            }],
            is_stdlib: false,
        };

        let main_fn = Function {
            prototype: make_proto("main", vec![], i64_ty),
            params: vec![],
            locals: vec![LocalDecl {
                name: Symbol::intern("r"),
                ty: i64_ty,
                mutable: false,
                param_mode: None,
            }],
            blocks: vec![Block {
                insts: vec![
                    Inst::WritePlace {
                        dst: Place::global(local_g, i64_ty, span),
                        src: Operand::Const(Literal::Int(10), i64_ty),
                    },
                    Inst::WritePlace {
                        dst: Place::global(shared_g, i64_ty, span),
                        src: Operand::Const(Literal::Int(20), i64_ty),
                    },
                    // Safe snapshot: g_local is NOT passed as CallArg::Mut here.
                    Inst::Call {
                        dst: Some(LocalId(0)),
                        callee: Symbol::intern("helper"),
                        args: vec![CallArg::Val {
                            op: Operand::Global(local_g, i64_ty),
                            snapshot: true,
                        }],
                        ret_ty: i64_ty,
                        span,
                    },
                    // Conflicting snapshot: g_local IS passed as CallArg::Mut -> keep snapshot = true.
                    Inst::Call {
                        dst: None,
                        callee: Symbol::intern("take_both"),
                        args: vec![
                            CallArg::Val {
                                op: Operand::Global(local_g, i64_ty),
                                snapshot: true,
                            },
                            CallArg::Mut(Place::global(local_g, i64_ty, span)),
                        ],
                        ret_ty: nil_ty,
                        span,
                    },
                    // Read uninit_g before write -> must NOT be promoted.
                    Inst::Assign {
                        dst: LocalId(0),
                        src: Operand::Global(uninit_g, i64_ty),
                        snapshot: false,
                    },
                    Inst::WritePlace {
                        dst: Place::global(uninit_g, i64_ty, span),
                        src: Operand::Const(Literal::Int(1), i64_ty),
                    },
                ],
                term: Terminator::Return(Some(Operand::Global(local_g, i64_ty))),
            }],
            is_stdlib: false,
        };

        let mut program = Program {
            globals: vec![(local_g, i64_ty), (shared_g, i64_ty), (uninit_g, i64_ty)],
            prototypes: vec![],
            functions: vec![helper, mut_callee, main_fn],
            file_id: span.file_id,
            store,
        };

        assert!(opt::const_fold::promote_main_globals(&mut program));
        verify_program(&program).unwrap();

        let remaining: Vec<&str> = program.globals.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(remaining, vec!["g_shared", "g_uninit"]);

        let main = program
            .functions
            .iter()
            .find(|f| f.prototype.name.as_str() == "main")
            .unwrap();
        let promoted_id = LocalId(1);
        assert!(matches!(
            main.blocks[0].term,
            Terminator::Return(Some(Operand::Local(id))) if id == promoted_id
        ));
        assert!(matches!(
            &main.blocks[0].insts[2],
            Inst::Call { args, .. }
                if matches!(args.as_slice(), [CallArg::Val { op: Operand::Local(id), snapshot: false }] if *id == promoted_id)
        ));
        assert!(matches!(
            &main.blocks[0].insts[3],
            Inst::Call { args, .. }
                if matches!(
                    args.as_slice(),
                    [
                        CallArg::Val { op: Operand::Local(id), snapshot: true },
                        CallArg::Mut(Place { root: PlaceRoot::Local(mid), .. })
                    ] if *id == promoted_id && *mid == promoted_id
                )
        ));
    }

    fn counted_loop_program() -> Program {
        let span = dummy_span();
        let mut store = TypeStorage::new();
        let i64_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Int(64))), span);
        let bool_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Bool)), span);
        let ptr_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::RawPointer)), span);
        let count_sym = Symbol::intern("count");
        let data_sym = Symbol::intern("data");
        let arr_cid = store.add_composite(syntax::ty::CompositeType {
            name: Symbol::intern("Arr"),
            template: None,
            fields: vec![(count_sym, i64_ty, false), (data_sym, ptr_ty, false)],
            cases: vec![],
            methods: vec![],
            types: std::collections::HashMap::new(),
            conformances: vec![],
        });
        let arr_id = store.add(TypeKind::Composite(arr_cid));
        let arr_ty = Type::new(arr_id, span);

        // bb0: i = 0; elem = 0; jmp bb1
        // bb1 (header):
        //   arr_copy = arr
        //   len_hdr = arr_copy.count     (forwarded to arr.count, hoisted to preheader by LICM!)
        //   cond = i < len_hdr
        //   br cond ? bb2 : bb3
        // bb2 (body):
        //   arr_body = arr
        //   len_body = arr_body.count    (forwarded to arr.count, hoisted & matched against len_hdr!)
        //   data_ptr = arr_body.data
        //   elem = BufferOp::Load(data_ptr, i, len_body)  [checked]
        //   i_alias = i
        //   next = i_alias + 1
        //   i = next
        //   jmp bb1
        // bb3: ret elem
        let func = Function {
            prototype: make_proto(
                "main",
                vec![Param {
                    name: Symbol::intern("arr"),
                    ty: arr_ty,
                    mode: ParamMode::Borrow,
                }],
                i64_ty,
            ),
            params: vec![LocalId(0)],
            locals: vec![
                LocalDecl {
                    name: Symbol::intern("arr"),
                    ty: arr_ty,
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
                    name: Symbol::intern("arr_copy"),
                    ty: arr_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("len_hdr"),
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
                LocalDecl {
                    name: Symbol::intern("arr_body"),
                    ty: arr_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("len_body"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("data_ptr"),
                    ty: ptr_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("elem"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("i_alias"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
                LocalDecl {
                    name: Symbol::intern("next"),
                    ty: i64_ty,
                    mutable: false,
                    param_mode: None,
                },
            ],
            blocks: vec![
                Block {
                    insts: vec![
                        Inst::WritePlace {
                            dst: Place::local(LocalId(1), i64_ty, span),
                            src: Operand::Const(Literal::Int(0), i64_ty),
                        },
                        Inst::Assign {
                            dst: LocalId(8),
                            src: Operand::Const(Literal::Int(0), i64_ty),
                            snapshot: false,
                        },
                    ],
                    term: Terminator::Jump(BlockId(1)),
                },
                Block {
                    insts: vec![
                        Inst::Assign {
                            dst: LocalId(2),
                            src: Operand::Local(LocalId(0)),
                            snapshot: false,
                        },
                        Inst::ReadPlace {
                            dst: LocalId(3),
                            src: Place {
                                root: PlaceRoot::Local(LocalId(2)),
                                fields: vec![(count_sym, i64_ty)],
                                ty: i64_ty,
                                span,
                            },
                            snapshot: false,
                        },
                        Inst::Intrinsic {
                            dst: Some(LocalId(4)),
                            op: Intrinsic::IntLt,
                            args: vec![Operand::Local(LocalId(1)), Operand::Local(LocalId(3))],
                            ret_ty: bool_ty,
                            span,
                        },
                    ],
                    term: Terminator::Branch {
                        cond: Operand::Local(LocalId(4)),
                        then_bb: BlockId(2),
                        else_bb: BlockId(3),
                    },
                },
                Block {
                    insts: vec![
                        Inst::Assign {
                            dst: LocalId(5),
                            src: Operand::Local(LocalId(0)),
                            snapshot: false,
                        },
                        Inst::ReadPlace {
                            dst: LocalId(6),
                            src: Place {
                                root: PlaceRoot::Local(LocalId(5)),
                                fields: vec![(count_sym, i64_ty)],
                                ty: i64_ty,
                                span,
                            },
                            snapshot: false,
                        },
                        Inst::ReadPlace {
                            dst: LocalId(7),
                            src: Place {
                                root: PlaceRoot::Local(LocalId(5)),
                                fields: vec![(data_sym, ptr_ty)],
                                ty: ptr_ty,
                                span,
                            },
                            snapshot: false,
                        },
                        Inst::BufferOp {
                            dst: Some(LocalId(8)),
                            op: BufferOp::Load,
                            elem_ty: i64_ty,
                            args: vec![
                                Operand::Local(LocalId(7)),
                                Operand::Local(LocalId(1)),
                                Operand::Local(LocalId(6)),
                            ],
                            checked: true,
                            span,
                        },
                        Inst::Assign {
                            dst: LocalId(9),
                            src: Operand::Local(LocalId(1)),
                            snapshot: false,
                        },
                        Inst::Intrinsic {
                            dst: Some(LocalId(10)),
                            op: Intrinsic::IntAdd,
                            args: vec![
                                Operand::Local(LocalId(9)),
                                Operand::Const(Literal::Int(1), i64_ty),
                            ],
                            ret_ty: i64_ty,
                            span,
                        },
                        Inst::Assign {
                            dst: LocalId(1),
                            src: Operand::Local(LocalId(10)),
                            snapshot: false,
                        },
                    ],
                    term: Terminator::Jump(BlockId(1)),
                },
                Block {
                    insts: vec![],
                    term: Terminator::Return(Some(Operand::Local(LocalId(8)))),
                },
            ],
            is_stdlib: false,
        };

        Program {
            globals: vec![],
            prototypes: vec![],
            functions: vec![func],
            file_id: span.file_id,
            store,
        }
    }

    fn load_checks(program: &Program) -> Vec<bool> {
        program.functions[0]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match inst {
                Inst::BufferOp {
                    op: BufferOp::Load,
                    checked,
                    ..
                } => Some(*checked),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn counted_loop_keeps_its_load_check_after_optimization() {
        let mut program = counted_loop_program();
        verify_program(&program).unwrap();
        opt::optimize(&mut program, OptLevel::Speed);
        verify_program(&program).unwrap();
        assert_eq!(load_checks(&program), vec![true]);
    }

    #[test]
    fn only_the_second_identical_check_in_a_block_is_eliminated() {
        let mut program = counted_loop_program();
        let body = &mut program.functions[0].blocks[2].insts;
        let load = body
            .iter()
            .position(|inst| {
                matches!(
                    inst,
                    Inst::BufferOp {
                        op: BufferOp::Load,
                        ..
                    }
                )
            })
            .unwrap();
        body.insert(load + 1, body[load].clone());
        verify_program(&program).unwrap();
        assert!(opt::bce::run(&mut program));
        verify_program(&program).unwrap();
        assert_eq!(load_checks(&program), vec![true, false]);
    }
}
