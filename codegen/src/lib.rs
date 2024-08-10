use std::collections::HashMap;

use builder::{Block, Expr as CppExpr, Function, Type as CppType, WhileLoop, DeclareVariable, FunctionArg, IfElse};
use syntax::{Decl, Expr, Spanned, Type, Value};

pub struct Compiler {
    block: Block,
    variables: HashMap<String, CppExpr>,
    functions: HashMap<String, Function>,
}

fn compile_type(ty: &Type) -> CppType {
    match ty {
        Type::Str => CppType::String,
        Type::Int => CppType::Int,
        Type::Float => CppType::Double,
        Type::Bool => CppType::Bool,
        Type::Char => CppType::Char,
        Type::Array(ty) => CppType::Vector(Box::new(compile_type(&ty.0))),
        Type::Ptr(ty) => CppType::Ptr(Box::new(compile_type(&ty.0))),
        Type::Variadic(_) => todo!(),
    }
}

impl Compiler {
    pub fn new() -> Self {
        let mut block = Block::new();

        block.add_include("<iostream>".to_string());
        block.add_include("<vector>".to_string());

        Self {
            block,
            variables: HashMap::new(),
            functions: HashMap::new(),
        }
    }

    fn compile_expr(&mut self, expr: &Expr, block: &mut Block) -> CppExpr {
        match expr {
            Expr::Value(ref val) => match val {
                Value::Str(s) => CppExpr::String(s.to_string()),
                Value::Int(i) => CppExpr::Integer(*i),
                Value::Float(f) => CppExpr::Double(*f),
                Value::Bool(b) => CppExpr::Bool(*b),
                Value::Char(c) => CppExpr::Char(*c),
            },
            Expr::Var(ref var) => {
                if let Some(expr) = self.variables.get(var) {
                    expr.clone()
                } else {
                    panic!("Variable {} not found", var);
                }
            }
            Expr::Array(ref items) => {
                let items: Vec<CppExpr> = items
                    .iter()
                    .map(|item| self.compile_expr(&item.0, block))
                    .collect();

                CppExpr::Vector(items)
            }
            Expr::Neg(e) => {
                let expr = self.compile_expr(&e.0, block);

                CppExpr::Neg(Box::new(expr))
            }
            Expr::BinOp(lhs, op, rhs) => {
                let lhs = self.compile_expr(&lhs.0, block);
                let rhs = self.compile_expr(&rhs.0, block);

                CppExpr::BinOp(Box::new(lhs), op.to_string(), Box::new(rhs))
            }
            Expr::FnCall(fn_name, args) => {
                let args = args.iter().map(|arg| self.compile_expr(&arg.0, block));

                if fn_name == "print" {
                    // TODO: remove this
                    return if args.len() == 0 {
                        CppExpr::Raw("std::cout << std::endl".to_string())
                    } else {
                        CppExpr::Raw(format!(
                            "std::cout << {} << std::endl",
                            args.map(|a| a.to_string())
                                .collect::<Vec<String>>()
                                .join(" << ")
                        ))
                    };
                }

                let args: Vec<CppExpr> = args.collect();

                self.functions.get(fn_name).expect("Function not found");

                CppExpr::FnCall {
                    name: fn_name.to_string(),
                    args,
                }
            }
            Expr::Ptr(expr) => {
                let expr = self.compile_expr(&expr.0, block);
                CppExpr::Deref(Box::new(expr))
            }
            Expr::Ref(expr) => {
                let expr = self.compile_expr(&expr.0, block);
                CppExpr::Ref(Box::new(expr))
            }
            Expr::Idx(expr, idx) => {
                let expr = self.compile_expr(&expr.0, block);
                let idx = self.compile_expr(&idx.0, block);
                CppExpr::Raw(format!("{}[{}]", expr, idx))
            }
            Expr::Dot(_, _) => todo!(),
            Expr::Not(expr) => {
                let expr = self.compile_expr(&expr.0, block);
                CppExpr::Raw(format!("!{}", expr))
            }
            Expr::Ternary { cond, then, r#else } => {
                let cond = self.compile_expr(&cond.0, block);
                let then = self.compile_expr(&then.0, block);
                let r#else = self.compile_expr(&r#else.0, block);

                CppExpr::Raw(format!("{} ? {} : {}", cond, then, r#else))
            }
        }
    }

    fn compile_decl(&mut self, decl: &Decl, block: &mut Block, is_global: bool) {
        match decl {
            Decl::Block(ref body) => {
                for decl in body {
                    self.compile_decl(&decl.0, block, false);
                }
            }
            Decl::If {
                ref cond,
                ref body,
                ref r#else,
            } => {
                let cond = self.compile_expr(&cond.0, block);
                let mut block_body = Block::new();
                self.compile_decl(body, &mut block_body, false);

                let mut ifelse = IfElse::new(cond, block_body);

                if let Some(r#else) = r#else.as_ref() {
                    let mut else_body = Block::new();
                    self.compile_decl(r#else, &mut else_body, false);
                    ifelse.set_else_block(else_body);
                }
            }
            Decl::Else(body) => {
                self.compile_decl(body, block, false);
            }
            Decl::Return(expr) => {
                if is_global {
                    panic!("Cannot return from global scope");
                }

                if let Some(expr) = expr {
                    let expr = self.compile_expr(&expr.0, block);
                    block.push_return(Some(expr));
                } else {
                    block.push_return(None);
                }
            }
            Decl::While(cond, body) => {
                let cond = self.compile_expr(&cond.0, block);
                let mut block_body = Block::new();
                self.compile_decl(body, &mut block_body, false);

                block.push_while_loop(WhileLoop::new(cond, block_body));
            }
            Decl::For {
                cond,
                init,
                inc,
                body,
            } => {
                let mut init_block = Block::new();
                self.compile_decl(&init.0, &mut init_block, false);

                let cond = self.compile_expr(&cond.0, block);

                let mut inc_block = Block::new();
                self.compile_decl(&inc.0, &mut inc_block, false);

                let mut block_body = Block::new();
                self.compile_decl(body, &mut block_body, false);

                let init = init_block.to_string();
                let mut init = init.trim().chars();
                init.next_back();

                let inc = inc_block.to_string();
                let mut inc = inc.trim().chars();
                inc.next_back();

                block.push_raw(format!(
                    "for ({}; {}; {}) {{\n{}\n}}",
                    init.as_str(),
                    cond,
                    inc.as_str(),
                    block_body
                        .to_string()
                        .trim_end()
                        .split("\n")
                        .map(|s| format!("\t{}", s))
                        .collect::<Vec<String>>()
                        .join("\n")
                ));
            }
            Decl::Break => {
                block.break_stmt();
            }
            Decl::Continue => {
                block.continue_stmt();
            }
            Decl::Let(ref name, ref expr, ref ty) => {
                let expr = self.compile_expr(&expr.0, block);

                let mut var = DeclareVariable::new(name.0.to_string(), expr);

                if let Some(ty) = ty.as_ref() {
                    var.set_type(compile_type(&ty.0))
                }

                println!("{}", var);

                let expr = var.to_expr();

                if is_global {
                    self.block.push_variable(var);
                } else {
                    block.push_variable(var);
                }
                self.variables.insert(name.0.clone(), expr);
            }
            Decl::Assign(lhs, rhs) => {
                let lhs = self.compile_expr(&lhs.0, block);
                let rhs = self.compile_expr(&rhs.0, block);

                block.push_assign(lhs, rhs);
            }
            Decl::Expr(expr) => {
                let expr = self.compile_expr(&expr.0, block);
                block.push_expr(expr);
            }
            Decl::Prototype { .. } => {
                let proto = self.compile_proto(&decl);

                self.functions
                    .insert(proto.get_name().to_string(), proto.clone());
                self.block.push_function(proto);
            }
            Decl::Fn { proto, body } => {
                let mut proto = self.compile_proto(&proto.0);

                let mut body_block = Block::new();
                self.compile_decl(&body, &mut body_block, false);

                proto.set_body(body_block);

                self.functions
                    .insert(proto.get_name().to_string(), proto.clone());
                self.block.push_function(proto);
            }
            Decl::Import(_, _) => todo!(),
        }
    }

    fn compile_proto(&mut self, proto: &Decl) -> Function {
        match proto {
            Decl::Prototype {
                fn_name,
                args,
                ty,
                is_extern,
                ..
            } => {
                let ret_ty = if let Some(ty) = ty.as_ref() {
                    compile_type(&ty.0)
                } else {
                    CppType::Void
                };

                let mut func = Function::new(fn_name.to_string(), ret_ty);

                for (name, ty) in args {
                    let ty = compile_type(&ty.0);
                    let param = FunctionArg::new(name.0.to_string(), ty);
                    self.variables.insert(name.0.clone(), param.to_expr());
                    func.push_arg(param);
                }

                func.set_extern(*is_extern);

                func
            }
            _ => panic!("Expected function prototype"),
        }
    }

    pub fn compile(&mut self, decl: &Vec<Spanned<Decl>>) {
        let mut main_block = Block::new();

        for decl in decl {
            self.compile_decl(&decl.0, &mut main_block, true);
        }

        let mut main = Function::new("main".to_string(), CppType::Int);

        main_block.push_return(Some(CppExpr::Integer(0)));
        main.set_body(main_block);

        self.block.push_function(main);
    }
}

impl ToString for Compiler {
    fn to_string(&self) -> String {
        self.block.to_string()
    }
}
