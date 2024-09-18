use std::fmt::Debug;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{any::Any, collections::HashMap};

use cfg::ControlFlowGraph;
use indexmap::IndexMap;
use optimisations::{CommonSubexpressionElimination, DeadCodeElimination, SsaConverter};
use symbol_table::{SymbolKind, SymbolTable};
use syntax::{parser, Error};
use syntax::{
    parser::{
        AstDecl, AstExpr, AstFunction, AstProtocol, AstPrototype, AstStruct, AstType,
        AstTypedIdentifier, AstValue, BinOp,
    },
    Span, Spanned,
};
use type_checker::TypeChecker;

pub mod cfg;
mod optimisations;
mod symbol_table;
mod type_checker;

#[derive(Debug, Clone)]
pub enum IrValue {
    IntLiteral(i64),
    FloatLiteral(f64),
    BoolLiteral(bool),
    StrLiteral(String),
    CharLiteral(char),
    Struct(String, Vec<IrExpr>),
}

impl From<&AstValue> for IrValue {
    fn from(value: &AstValue) -> Self {
        match value {
            AstValue::Int(i) => IrValue::IntLiteral(*i),
            AstValue::Float(f) => IrValue::FloatLiteral(*f),
            AstValue::Bool(b) => IrValue::BoolLiteral(*b),
            AstValue::Str(s) => IrValue::StrLiteral(s.clone()),
            AstValue::Char(c) => IrValue::CharLiteral(*c),
        }
    }
}

trait AstVisitor {
    fn register_decl(&mut self, decl: &Spanned<AstDecl>) -> Result<(), Error>;
    fn register_function(
        &mut self,
        func: &Spanned<AstFunction>,
        struct_name: Option<&String>,
    ) -> Result<String, Error>;
    fn register_struct(&mut self, struct_def: &Spanned<AstStruct>) -> Result<(), Error>;
    fn register_protocol(&mut self, protocol_def: &Spanned<AstProtocol>) -> Result<(), Error>;
    fn register_type(&mut self, ty: &AstTypedIdentifier) -> Result<(), Error>;

    fn decl_type_parse(&mut self, decl: &Spanned<AstDecl>) -> Result<(), Error>;
    fn function_type_parse(
        &mut self,
        func: &Spanned<AstFunction>,
        struct_name: Option<&String>,
    ) -> Result<(), Error>;
    fn struct_type_parse(&mut self, struct_def: &Spanned<AstStruct>) -> Result<(), Error>;

    fn visit_decl(&mut self, decl: &Spanned<AstDecl>) -> Result<(), Error>;
    fn visit_function(
        &mut self,
        func: &Spanned<AstFunction>,
        struct_name: Option<&String>,
    ) -> Result<String, Error>;
    fn visit_struct(&mut self, struct_def: &Spanned<AstStruct>) -> Result<(), Error>;
    fn visit_protocol(&mut self, protocol_def: &Spanned<AstProtocol>) -> Result<(), Error>;
    fn visit_expr(&mut self, expr: &Spanned<AstExpr>) -> Result<IrExpr, Error>;
    fn visit_stmt(&mut self, stmt: &Spanned<AstDecl>) -> Result<(), Error>;
    fn visit_type(&mut self, ty: &AstTypedIdentifier) -> Result<(), Error>;
}

pub trait IrInstruction: Debug {
    fn operands(&self) -> Vec<&IrOperand>;
    fn operands_mut(&mut self) -> Vec<&mut IrOperand>;
    fn as_any(&self) -> &dyn Any;
    fn result_name(&self) -> &str;
    fn is_side_effect(&self) -> bool;
    fn result_type(&self) -> IrType;
}

#[derive(Debug, Clone)]
pub enum IrOperand {
    Variable(String),
    Constant(IrValue),
}

#[derive(Debug, Clone)]
pub struct BinaryOp {
    pub op: BinOp,
    pub lhs: IrOperand,
    pub rhs: IrOperand,
    pub result: IrOperand,
    pub result_type: IrType,
}

impl IrInstruction for BinaryOp {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![&self.lhs, &self.rhs, &self.result]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![&mut self.lhs, &mut self.rhs, &mut self.result]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        match &self.result {
            IrOperand::Variable(name) => name,
            _ => panic!("Binary operation result should be a variable"),
        }
    }

    fn is_side_effect(&self) -> bool {
        false
    }

    fn result_type(&self) -> IrType {
        self.result_type.clone()
    }
}

#[derive(Debug, Clone)]
pub struct UnaryOp {
    pub op: parser::UnaryOp,
    pub expr: IrOperand,
    pub result: IrOperand,
    pub result_type: IrType,
}

impl IrInstruction for UnaryOp {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![&self.expr, &self.result]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![&mut self.expr, &mut self.result]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        match &self.result {
            IrOperand::Variable(name) => name,
            _ => panic!("Unary operation result should be a variable"),
        }
    }

    fn is_side_effect(&self) -> bool {
        false
    }

    fn result_type(&self) -> IrType {
        self.result_type.clone()
    }
}

#[derive(Debug)]
pub struct IrCompiler {
    symbol_table: SymbolTable,
    type_checker: TypeChecker,
    current_function: Option<IrFunction>,
    pub functions: HashMap<String, IrFunction>,
    pub structs: HashMap<String, IrStruct>,
    pub cfg: ControlFlowGraph,
    current_block: Option<usize>,
    protocols: HashMap<String, AstProtocol>,
}

impl IrCompiler {
    pub fn new() -> Self {
        let mut symbol_table = SymbolTable::new();
        let mut structs = HashMap::new();
        let mut functions = HashMap::new();

        // add built-in types
        symbol_table.add_symbol("Builtin", SymbolKind::Struct("Builtin".to_string()));
        let methods = vec![
            "icmp_add", "icmp_sub", "icmp_mul", "icmp_div", "icmp_mod", "icmp_eq", "icmp_ne",
            "icmp_lt", "icmp_gt", "icmp_le", "icmp_ge",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<String>>();

        for method in methods.iter() {
            let name = format!("{}::{}", "Builtin", method.clone());
            functions.insert(
                name.clone(),
                IrFunction {
                    name: name.clone(),
                    params: vec![
                        IrVariable {
                            name: "lhs".to_string(),
                            ty: IrType::Int(IntType::Signed(IntSize::Bits64)),
                        },
                        IrVariable {
                            name: "rhs".to_string(),
                            ty: IrType::Int(IntType::Signed(IntSize::Bits64)),
                        },
                    ],
                    entry_block: None,
                    return_type: IrType::Int(IntType::Signed(IntSize::Bits64)),
                    generic_params: vec![],
                    is_method: false,
                    struct_name: None,
                },
            );
            symbol_table.add_symbol(name.clone(), SymbolKind::Function(name.clone()));
        }

        structs.insert(
            "Builtin".to_string(),
            IrStruct {
                name: "Builtin".to_string(),
                fields: HashMap::new(),
                generic_params: vec![],
                methods,
                type_aliases: IndexMap::new(),
                protocols: vec![],
            },
        );

        Self {
            symbol_table,
            type_checker: TypeChecker::new(),
            current_function: None,
            functions,
            structs,
            cfg: ControlFlowGraph::new(),
            current_block: None,
            protocols: HashMap::new(),
        }
    }

    pub fn compile(&mut self, ast: &[Spanned<AstDecl>]) -> Result<(), Error> {
        for decl in ast {
            self.register_decl(decl)?;
        }

        // now do a pass of all the function prototypes as they might be used before they are defined
        for decl in ast {
            self.decl_type_parse(decl)?;
        }

        for decl in ast {
            self.visit_decl(decl)?;
        }

        let mut ssa_converter = SsaConverter::new();
        ssa_converter.convert(&mut self.cfg);
        ssa_converter.insert_phi_nodes(&mut self.cfg);

        let cse = CommonSubexpressionElimination;
        cse.optimize(&mut self.cfg);

        let dce = DeadCodeElimination;
        dce.optimize(&mut self.cfg);

        Ok(())
    }
}

impl AstVisitor for IrCompiler {
    fn register_decl(&mut self, (decl, span): &Spanned<AstDecl>) -> Result<(), Error> {
        match decl {
            AstDecl::Fn(func) => {
                self.register_function(func, None)?;
                Ok(())
            }
            AstDecl::Struct(struct_def) => {
                self.register_struct(struct_def)?;
                Ok(())
            }
            AstDecl::Protocol(protocol_def) => {
                self.register_protocol(protocol_def)?;
                Ok(())
            }
            AstDecl::Type(ty) => {
                self.register_type(ty)?;
                Ok(())
            }
            _ => todo!("Implement other declaration types"),
        }
    }

    fn register_function(
        &mut self,
        (func, span): &Spanned<AstFunction>,
        struct_name: Option<&String>,
    ) -> Result<String, Error> {
        let fn_name = if let Some(struct_name) = struct_name {
            format!("{}::{}", struct_name, func.prototype.0.name.0.clone())
        } else {
            func.prototype.0.name.0.clone()
        };

        let mut ir_function = IrFunction::new(fn_name.clone());
        ir_function.generic_params = func.prototype.0.generic_params.clone();

        self.symbol_table
            .add_symbol(fn_name.clone(), SymbolKind::Function(fn_name.clone()));

        if let Some(struct_name) = struct_name {
            ir_function.is_method = true;
            ir_function.struct_name = Some(struct_name.clone());
        }

        self.functions.insert(fn_name.clone(), ir_function);

        Ok(func.prototype.0.name.0.clone())
    }

    fn register_struct(&mut self, (struct_def, span): &Spanned<AstStruct>) -> Result<(), Error> {
        let mut ir_struct = IrStruct::new(struct_def.name.clone());
        ir_struct.generic_params = struct_def
            .generic_params
            .iter()
            .map(|p| p.0.clone())
            .collect();

        ir_struct.protocols = struct_def.protocols.iter().map(|p| p.0.clone()).collect();

        for method in &struct_def.methods {
            ir_struct
                .methods
                .push(self.register_function(method, Some(&struct_def.name))?);
        }

        self.symbol_table.add_symbol(
            struct_def.name.clone(),
            SymbolKind::Struct(ir_struct.name.clone()),
        );
        self.structs.insert(struct_def.name.clone(), ir_struct);

        Ok(())
    }

    fn register_protocol(&mut self, protocol_def: &Spanned<AstProtocol>) -> Result<(), Error> {
        self.protocols
            .insert(protocol_def.0.name.clone(), protocol_def.0.clone());
        Ok(())
    }

    fn register_type(&mut self, ty: &AstTypedIdentifier) -> Result<(), Error> {
        // nothing needs to be done here
        Ok(())
    }

    fn visit_decl(&mut self, (decl, _): &Spanned<AstDecl>) -> Result<(), Error> {
        match decl {
            AstDecl::Fn(func) => {
                self.visit_function(func, None)?;
                Ok(())
            }
            AstDecl::Struct(struct_def) => {
                self.visit_struct(struct_def)?;
                Ok(())
            }
            AstDecl::Protocol(protocol_def) => {
                self.visit_protocol(protocol_def)?;
                Ok(())
            }
            AstDecl::Type(ty) => {
                self.visit_type(ty)?;
                Ok(())
            }
            _ => todo!("Implement other declaration types"),
        }
    }

    fn visit_function(
        &mut self,
        func: &Spanned<AstFunction>,
        struct_name: Option<&String>,
    ) -> Result<String, Error> {
        let fn_name = if let Some(struct_name) = struct_name {
            format!("{}::{}", struct_name, func.0.prototype.0.name.0.clone())
        } else {
            func.0.prototype.0.name.0.clone()
        };

        let ir_function = self.functions.get(&fn_name).unwrap();

        self.symbol_table.enter_scope();

        for param in &func.0.prototype.0.generic_params {
            self.symbol_table.add_symbol(
                param.0.clone(),
                SymbolKind::Type(IrType::Generic(param.0.clone())),
            );
        }

        for param in &ir_function.params {
            self.symbol_table
                .add_symbol(param.name.clone(), SymbolKind::Variable(param.clone()));
        }

        self.current_function = Some(ir_function.clone());

        let entry_block = self.new_block();
        self.current_function.as_mut().unwrap().entry_block = Some(entry_block);
        self.set_current_block(entry_block);

        for stmt in &func.0.body {
            self.visit_stmt(stmt)?;
        }

        let function = self.current_function.take().unwrap();
        self.functions.insert(fn_name.clone(), function);

        self.symbol_table.exit_scope();
        Ok(func.0.prototype.0.name.0.clone())
    }

    fn visit_struct(&mut self, (struct_def, _): &Spanned<AstStruct>) -> Result<(), Error> {
        self.symbol_table.enter_scope();

        for (param, _) in &struct_def.generic_params {
            self.symbol_table.add_symbol(
                param.clone(),
                SymbolKind::Type(IrType::Generic(param.clone())),
            );
        }

        {
            let fields = &mut self.structs.get_mut(&struct_def.name).unwrap().fields;
            for field in &struct_def.fields {
                let ir_type = self
                    .type_checker
                    .convert_type(&field.ty, &self.symbol_table)?;
                fields.insert(field.name.0.clone(), ir_type);
            }
        }

        for method in &struct_def.methods {
            self.visit_function(method, Some(&struct_def.name))?;
        }

        self.symbol_table.exit_scope();

        self.symbol_table.add_symbol(
            struct_def.name.clone(),
            SymbolKind::Struct(struct_def.name.clone()),
        );

        Ok(())
    }

    fn visit_protocol(&mut self, _: &Spanned<AstProtocol>) -> Result<(), Error> {
        // nothing needs to be done here
        Ok(())
    }

    fn visit_expr(&mut self, expr: &Spanned<AstExpr>) -> Result<IrExpr, Error> {
        let ty = self.type_checker.check_expr(
            &self.symbol_table,
            &self.structs,
            &self.functions,
            expr,
        )?;
        match &expr.0 {
            AstExpr::Value(value) => Ok(IrExpr::new(
                ty,
                IrExprKind::Value(self.convert_value(value)),
            )),
            AstExpr::Var(name) => Ok(IrExpr::new(
                ty,
                IrExprKind::Var(IrOperand::Variable(name.clone())),
            )),
            AstExpr::BinOp(lhs, op, rhs) => {
                let lhs = self.visit_expr(lhs)?;
                let rhs = self.visit_expr(rhs)?;
                let result = IrOperand::Variable(self.generate_temp_var());
                let bin_op = BinaryOp {
                    op: op.clone(),
                    lhs: lhs.to_operand(),
                    rhs: rhs.to_operand(),
                    result: result.clone(),
                    result_type: ty.clone(),
                };
                self.add_instruction(Box::new(bin_op));
                Ok(IrExpr::new(ty, IrExprKind::Var(result)))
            }
            AstExpr::UnaryOp(op, expr) => {
                let ir_expr = self.visit_expr(expr)?;
                let result = IrOperand::Variable(self.generate_temp_var());
                let unary_op = UnaryOp {
                    op: op.clone(),
                    expr: ir_expr.to_operand(),
                    result: result.clone(),
                    result_type: ty.clone(),
                };
                self.add_instruction(Box::new(unary_op));
                Ok(IrExpr::new(ty, IrExprKind::Var(result)))
            }
            AstExpr::StructInstantiation(name, generic_params, fields) => {
                let instantiated_params = if generic_params.is_empty() {
                    vec![]
                } else {
                    let instantiated_params = generic_params
                        .iter()
                        .map(|tp| self.type_checker.convert_type(tp, &self.symbol_table))
                        .collect::<Result<Vec<_>, _>>()?;
                    instantiated_params
                };

                let instantiated_type = IrType::Struct(name.0.clone(), instantiated_params);

                let mut ir_fields = Vec::new();
                for (field_name, field_expr) in fields {
                    let ir_expr = self.visit_expr(field_expr)?;
                    ir_fields.push((field_name.0.clone(), ir_expr));
                }

                let result = IrOperand::Variable(self.generate_temp_var());
                self.add_instruction(Box::new(StructInstantiation {
                    name: name.0.clone(),
                    generic_params: generic_params.clone(),
                    fields: ir_fields,
                    result: result.clone(),
                    instantiated_type: instantiated_type.clone(),
                }));

                Ok(IrExpr::new(instantiated_type, IrExprKind::Var(result)))
            }
            AstExpr::Call(expr_callable, generic_params, args) => {
                let result = IrOperand::Variable(self.generate_temp_var());
                let callable = self.visit_expr(expr_callable)?;

                let mut ir_args = Vec::new();
                for arg in args {
                    ir_args.push(self.visit_expr(arg)?);
                }

                let symbol = match callable.kind {
                    IrExprKind::Var(IrOperand::Variable(name)) => {
                        self.symbol_table.lookup(&name).ok_or_else(|| {
                            Error::custom(
                                expr_callable.1.clone(),
                                "What you are attempting to call is undefined",
                            )
                        })?
                    }
                    _ => Err(Error::custom(
                        expr_callable.1.clone(),
                        "Expression is not callable.",
                    ))?,
                };

                let func = match symbol {
                    SymbolKind::Function(f) => self.functions.get(f).unwrap(),
                    _ => Err(Error::custom(
                        Span::default(),
                        "Expected something callable, got something else",
                    ))?,
                };

                let return_type = func.return_type.clone();
                self.add_instruction(Box::new(FunctionCall {
                    name: func.name.clone(),
                    args: ir_args,
                    generic_params: generic_params.clone(),
                    result: result.clone(),
                    return_type: return_type.clone(),
                }));

                Ok(IrExpr::new(return_type, IrExprKind::Var(result)))
            }
            AstExpr::Access(lhs, field_or_method) => {
                let lhs_expr = self.visit_expr(lhs)?;

                let (struct_name, _) = match &lhs_expr.ty {
                    IrType::Struct(struct_name, _) => (struct_name, field_or_method),
                    _ => Err(Error::custom(
                        lhs.1.clone(),
                        "Expected struct, got something else",
                    ))?,
                };

                let (is_method, is_field) = {
                    let struct_def = self.structs.get(struct_name).unwrap();
                    (
                        struct_def.methods.contains(&field_or_method.0),
                        struct_def.fields.contains_key(&field_or_method.0),
                    )
                };

                // if the field is a method
                if is_method {
                    let fn_name = format!("{}::{}", struct_name, field_or_method.0);
                    Ok(IrExpr::new(
                        IrType::Function(fn_name.clone()),
                        IrExprKind::Var(IrOperand::Variable(fn_name)),
                    ))
                } else if is_field {
                    let field_ty = self
                        .structs
                        .get(struct_name)
                        .unwrap()
                        .fields
                        .get(&field_or_method.0)
                        .unwrap()
                        .clone();

                    let result = IrOperand::Variable(self.generate_temp_var());
                    self.add_instruction(Box::new(FieldAccess {
                        struct_name: struct_name.clone(),
                        field_name: field_or_method.0.clone(),
                        result: result.clone(),
                        result_type: field_ty.clone(),
                        instance: lhs_expr.to_operand(),
                    }));

                    Ok(IrExpr::new(field_ty, IrExprKind::Var(result)))
                } else {
                    Err(Error::custom(
                        lhs.1.clone(),
                        format!(
                            "Field/Method {} not found in struct {}",
                            field_or_method.0, struct_name
                        ),
                    ))
                }
            }
            i => {
                println!("{:?}", i);
                todo!("Implement other expression types");
            }
        }
    }

    fn visit_type(&mut self, ty: &AstTypedIdentifier) -> Result<(), Error> {
        let ir_type = self.type_checker.convert_type(&ty.ty, &self.symbol_table)?;
        self.symbol_table
            .add_symbol(ty.name.0.clone(), SymbolKind::Type(ir_type));
        Ok(())
    }

    fn visit_stmt(&mut self, (stmt, _): &Spanned<AstDecl>) -> Result<(), Error> {
        match stmt {
            AstDecl::Let(name, expr, types) => {
                let ir_expr = self.visit_expr(expr)?;
                let ir_var = IrVariable {
                    name: name.0.clone(),
                    ty: ir_expr.ty.clone(),
                };

                if let Some(ir_type) = types {
                    if self
                        .type_checker
                        .convert_type(ir_type, &self.symbol_table)?
                        != ir_expr.ty
                    {
                        return Err(Error::custom(
                            ir_type.1.clone(),
                            format!(
                                "Type mismatch. Expected {:?}, got {:?}",
                                ir_type, ir_expr.ty
                            ),
                        ));
                    }
                }

                self.symbol_table
                    .add_symbol(name.0.clone(), SymbolKind::Variable(ir_var));
                self.add_instruction(Box::new(Store {
                    dest: IrOperand::Variable(name.0.clone()),
                    value: ir_expr,
                }));
                Ok(())
            }
            AstDecl::Return(expr) => {
                let ir_expr = expr.as_ref().map(|e| self.visit_expr(e)).transpose()?;
                self.add_instruction(Box::new(Return { value: ir_expr }));
                Ok(())
            }
            AstDecl::If { cond, body, r#else } => self.visit_if_stmt(cond, body, r#else),
            AstDecl::While(condition, body) => self.visit_while_stmt(condition, body),
            AstDecl::For {
                init,
                cond,
                inc,
                body,
            } => self.visit_for_stmt(init, cond, inc, body),
            AstDecl::Break => todo!(),
            AstDecl::Continue => todo!(),
            AstDecl::Assign(lhs, rhs) => {
                let ir_rhs = self.visit_expr(rhs)?;
                let ir_lhs = self.visit_expr(lhs)?;
                self.add_instruction(Box::new(Store {
                    dest: ir_lhs.to_operand(),
                    value: ir_rhs,
                }));
                Ok(())
            }
            AstDecl::Expr(expr) => {
                self.visit_expr(expr)?;
                Ok(())
            }
            AstDecl::Type(ty) => {
                self.visit_type(ty)?;
                Ok(())
            }
            _ => unimplemented!(),
        }
    }

    fn decl_type_parse(&mut self, decl: &Spanned<AstDecl>) -> Result<(), Error> {
        match &decl.0 {
            AstDecl::Fn(func) => {
                self.function_type_parse(func, None)?;
                Ok(())
            }
            AstDecl::Struct(struct_def) => {
                self.struct_type_parse(struct_def)?;
                Ok(())
            }
            AstDecl::Protocol(_) => Ok(()),
            AstDecl::Type(_) => Ok(()),
            _ => todo!(),
        }
    }

    fn function_type_parse(
        &mut self,
        func: &Spanned<AstFunction>,
        struct_name: Option<&String>,
    ) -> Result<(), Error> {
        let fn_name = if let Some(struct_name) = struct_name {
            format!("{}::{}", struct_name, func.0.prototype.0.name.0.clone())
        } else {
            func.0.prototype.0.name.0.clone()
        };

        let ir_function = self.functions.get_mut(&fn_name).unwrap();

        self.symbol_table.enter_scope();

        for param in &func.0.prototype.0.generic_params {
            self.symbol_table.add_symbol(
                param.0.clone(),
                SymbolKind::Type(IrType::Generic(param.0.clone())),
            );
        }

        for param in &func.0.prototype.0.params {
            let ir_var = IrVariable {
                name: param.name.0.clone(),
                ty: self
                    .type_checker
                    .convert_type(&param.ty, &self.symbol_table)?,
            };
            self.symbol_table
                .add_symbol(param.name.0.clone(), SymbolKind::Variable(ir_var.clone()));
            ir_function.params.push(ir_var);
        }

        if let Some(ref return_ty) = func.0.prototype.0.ty {
            ir_function.return_type = self
                .type_checker
                .convert_type(&return_ty, &self.symbol_table)?;
        }

        self.symbol_table.exit_scope();

        Ok(())
    }

    fn struct_type_parse(&mut self, (struct_def, _): &Spanned<AstStruct>) -> Result<(), Error> {
        self.symbol_table.enter_scope();

        for (param, _) in &struct_def.generic_params {
            self.symbol_table.add_symbol(
                param.clone(),
                SymbolKind::Type(IrType::Generic(param.clone())),
            );
        }

        // {
        //     let fields = &mut self.structs.get_mut(&struct_def.name).unwrap().fields;
        //     for field in &struct_def.fields {
        //         let ir_type = self
        //             .type_checker
        //             .convert_type(&field.ty, &self.symbol_table)?;
        //         fields.insert(field.name.0.clone(), ir_type);
        //     }
        // }

        for method in &struct_def.methods {
            self.function_type_parse(method, Some(&struct_def.name))?;
        }

        self.symbol_table.exit_scope();

        self.symbol_table.add_symbol(
            struct_def.name.clone(),
            SymbolKind::Struct(struct_def.name.clone()),
        );

        Ok(())
    }
}

impl IrCompiler {
    fn convert_value(&self, value: &AstValue) -> IrValue {
        value.into()
    }

    fn generate_temp_var(&self) -> String {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!("_t{}", id)
    }

    fn new_block(&mut self) -> usize {
        self.cfg.add_block()
    }

    fn set_current_block(&mut self, block: usize) {
        self.current_block = Some(block);
    }

    fn add_instruction(&mut self, instruction: Box<dyn IrInstruction>) {
        if let Some(block) = self.current_block {
            self.cfg.blocks[block].instructions.push(instruction);
        }
    }

    fn create_edge(&mut self, from: usize, to: usize) {
        self.cfg.add_edge(from, to);
    }

    fn visit_if_stmt(
        &mut self,
        condition: &Spanned<AstExpr>,
        then_branch: &[Spanned<AstDecl>],
        else_branch: &Option<Box<Spanned<AstDecl>>>,
    ) -> Result<(), Error> {
        let cond_expr = self.visit_expr(condition)?;
        let then_block = self.new_block();
        let else_block = self.new_block();
        let merge_block = self.new_block();

        let current_block = self.current_block.unwrap();
        self.add_instruction(Box::new(Branch {
            condition: cond_expr,
            true_block: then_block,
            false_block: else_block,
        }));

        self.create_edge(current_block, then_block);
        self.create_edge(current_block, else_block);

        self.set_current_block(then_block);
        for stmt in then_branch {
            self.visit_stmt(stmt)?;
        }
        self.add_instruction(Box::new(Jump {
            target: merge_block,
        }));
        self.create_edge(then_block, merge_block);

        self.set_current_block(else_block);
        if let Some(else_stmts) = else_branch {
            if let AstDecl::If { cond, body, r#else } = &else_stmts.0 {
                self.visit_if_stmt(cond, body, r#else)?;
            } else if let AstDecl::Else(else_stmts) = &else_stmts.0 {
                for stmt in else_stmts {
                    self.visit_stmt(stmt)?;
                }
            } else {
                unreachable!();
            }
        }
        self.add_instruction(Box::new(Jump {
            target: merge_block,
        }));
        self.create_edge(else_block, merge_block);

        self.set_current_block(merge_block);
        Ok(())
    }

    fn visit_while_stmt(
        &mut self,
        condition: &Spanned<AstExpr>,
        body: &[Spanned<AstDecl>],
    ) -> Result<(), Error> {
        let header_block = self.new_block();
        let body_block = self.new_block();
        let exit_block = self.new_block();

        let current_block = self.current_block.unwrap();
        self.add_instruction(Box::new(Jump {
            target: header_block,
        }));
        self.create_edge(current_block, header_block);

        self.set_current_block(header_block);
        let cond_expr = self.visit_expr(condition)?;
        self.add_instruction(Box::new(Branch {
            condition: cond_expr,
            true_block: body_block,
            false_block: exit_block,
        }));
        self.create_edge(header_block, body_block);
        self.create_edge(header_block, exit_block);

        self.set_current_block(body_block);
        for stmt in body {
            self.visit_stmt(stmt)?;
        }
        self.add_instruction(Box::new(Jump {
            target: header_block,
        }));
        self.create_edge(body_block, header_block);

        self.set_current_block(exit_block);

        Ok(())
    }

    fn visit_for_stmt(
        &mut self,
        init: &Spanned<AstDecl>,
        condition: &Spanned<AstExpr>,
        increment: &Spanned<AstDecl>,
        body: &[Spanned<AstDecl>],
    ) -> Result<(), Error> {
        self.visit_stmt(init)?;

        let header_block = self.new_block();
        let body_block = self.new_block();
        let increment_block = self.new_block();
        let exit_block = self.new_block();

        let current_block = self.current_block.unwrap();
        self.add_instruction(Box::new(Jump {
            target: header_block,
        }));
        self.create_edge(current_block, header_block);

        self.set_current_block(header_block);
        let cond_expr = self.visit_expr(condition)?;
        self.add_instruction(Box::new(Branch {
            condition: cond_expr,
            true_block: body_block,
            false_block: exit_block,
        }));
        self.create_edge(header_block, body_block);
        self.create_edge(header_block, exit_block);

        self.set_current_block(body_block);
        for stmt in body {
            self.visit_stmt(stmt)?;
        }
        self.add_instruction(Box::new(Jump {
            target: increment_block,
        }));
        self.create_edge(body_block, increment_block);

        self.set_current_block(increment_block);
        self.visit_stmt(increment)?;
        self.add_instruction(Box::new(Jump {
            target: header_block,
        }));
        self.create_edge(increment_block, header_block);

        self.set_current_block(exit_block);

        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum IrLiteral {
    IntLiteral,
    FloatLiteral,
    BoolLiteral,
    StrLiteral,
    CharLiteral,
}

#[derive(Debug, Clone)]
pub enum IrType {
    Void,
    Int(IntType),
    Float(FloatPrecision),
    Struct(String, Vec<IrType>),
    Generic(String),
    RawPointer,
    Word,
    Function(String),
    Literal(IrLiteral),
}

impl PartialEq for IrType {
    fn eq(&self, other: &Self) -> bool {
        // if literal allow any non literal of same type to match
        match (self, other) {
            (IrType::Literal(_), _) => true,
            (_, IrType::Literal(_)) => true,
            (IrType::Int(_), IrType::Int(_)) => true,
            (IrType::Float(_), IrType::Float(_)) => true,
            (IrType::Struct(a, _), IrType::Struct(b, _)) => a == b,
            (IrType::Generic(a), IrType::Generic(b)) => a == b,
            (IrType::RawPointer, IrType::RawPointer) => true,
            (IrType::Word, IrType::Word) => true,
            (IrType::Function(a), IrType::Function(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum IntType {
    Signed(IntSize),
    Unsigned(IntSize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum IntSize {
    Bits1,
    Bits8,
    Bits16,
    Bits32,
    Bits64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FloatPrecision {
    IEEE32,
    IEEE64,
}

#[derive(Debug, Clone)]
pub struct IrVariable {
    pub name: String,
    pub ty: IrType,
}

#[derive(Debug, Clone)]
pub struct IrExpr {
    pub ty: IrType,
    pub kind: IrExprKind,
}

impl IrExpr {
    pub fn new(ty: IrType, kind: IrExprKind) -> Self {
        Self { ty, kind }
    }

    pub fn to_operand(&self) -> IrOperand {
        match &self.kind {
            IrExprKind::Value(value) => IrOperand::Constant(value.clone()),
            IrExprKind::Var(name) => name.clone(),
            _ => panic!("Cannot convert complex expression to operand"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum IrExprKind {
    Value(IrValue),
    Var(IrOperand),
    BinOp(Box<IrExpr>, BinOp, Box<IrExpr>),
    UnaryOp(parser::UnaryOp, Box<IrExpr>),
}

#[derive(Debug, Clone)]
pub struct IrFunction {
    pub name: String,
    pub params: Vec<IrVariable>,
    pub entry_block: Option<usize>,
    pub return_type: IrType,
    pub generic_params: Vec<Spanned<String>>,
    pub is_method: bool,
    pub struct_name: Option<String>,
}

impl IrFunction {
    fn new(name: String) -> Self {
        Self {
            name,
            params: vec![],
            entry_block: None,
            return_type: IrType::Void,
            generic_params: vec![],
            is_method: false,
            struct_name: None,
        }
    }
}

#[derive(Debug)]
pub struct IrStruct {
    pub name: String,
    pub fields: HashMap<String, IrType>,
    pub methods: Vec<String>,
    pub type_aliases: IndexMap<String, IrType>,
    pub generic_params: Vec<String>,
    pub protocols: Vec<String>,
}

impl IrStruct {
    fn new(name: String) -> Self {
        Self {
            name,
            fields: HashMap::new(),
            generic_params: vec![],
            methods: Vec::new(),
            type_aliases: IndexMap::new(),
            protocols: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Store {
    pub dest: IrOperand,
    pub value: IrExpr,
}

impl IrInstruction for Store {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![&self.dest]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![&mut self.dest]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        match &self.dest {
            IrOperand::Variable(name) => name,
            _ => panic!("Store destination should be a variable"),
        }
    }

    fn is_side_effect(&self) -> bool {
        true
    }

    fn result_type(&self) -> IrType {
        self.value.ty.clone()
    }
}

#[derive(Debug, Clone)]
pub struct Return {
    pub value: Option<IrExpr>,
}

impl IrInstruction for Return {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        ""
    }

    fn is_side_effect(&self) -> bool {
        true
    }

    fn result_type(&self) -> IrType {
        IrType::Void
    }
}

#[derive(Debug, Clone)]
pub struct Branch {
    pub condition: IrExpr,
    pub true_block: usize,
    pub false_block: usize,
}

impl IrInstruction for Branch {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        ""
    }

    fn is_side_effect(&self) -> bool {
        true
    }

    fn result_type(&self) -> IrType {
        IrType::Void
    }
}

#[derive(Debug, Clone)]
pub struct Jump {
    pub target: usize,
}

impl IrInstruction for Jump {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        ""
    }

    fn is_side_effect(&self) -> bool {
        true
    }

    fn result_type(&self) -> IrType {
        IrType::Void
    }
}

#[derive(Debug, Clone)]
pub struct Phi {
    pub result: IrOperand,
    pub incoming: Vec<(IrOperand, usize)>,
}

impl IrInstruction for Phi {
    fn operands(&self) -> Vec<&IrOperand> {
        let mut ops = vec![&self.result];
        ops.extend(self.incoming.iter().map(|(op, _)| op));
        ops
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        let mut ops = vec![&mut self.result];
        ops.extend(self.incoming.iter_mut().map(|(op, _)| op));
        ops
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        match &self.result {
            IrOperand::Variable(name) => name,
            _ => panic!("Phi result should be a variable"),
        }
    }

    fn is_side_effect(&self) -> bool {
        false
    }

    fn result_type(&self) -> IrType {
        match &self.incoming[0].0 {
            IrOperand::Variable(name) => todo!("Implement type lookup for variables"),
            IrOperand::Constant(value) => todo!("Implement type inference for constants"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FunctionCall {
    pub name: String,
    pub args: Vec<IrExpr>,
    pub generic_params: Vec<Spanned<AstType>>,
    pub result: IrOperand,
    pub return_type: IrType,
}

impl IrInstruction for FunctionCall {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        match &self.result {
            IrOperand::Variable(name) => name,
            _ => panic!("Function call result should be a variable"),
        }
    }

    fn is_side_effect(&self) -> bool {
        true
    }

    fn result_type(&self) -> IrType {
        self.return_type.clone()
    }
}

#[derive(Debug, Clone)]
pub struct StructInstantiation {
    pub name: String,
    pub generic_params: Vec<Spanned<AstType>>,
    pub fields: Vec<(String, IrExpr)>,
    pub result: IrOperand,
    pub instantiated_type: IrType,
}

impl IrInstruction for StructInstantiation {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        match &self.result {
            IrOperand::Variable(name) => name,
            _ => panic!("Struct instantiation result should be a variable"),
        }
    }

    fn is_side_effect(&self) -> bool {
        true
    }

    fn result_type(&self) -> IrType {
        self.instantiated_type.clone()
    }
}

#[derive(Debug, Clone)]
pub struct FieldAccess {
    pub struct_name: String,
    pub field_name: String,
    pub instance: IrOperand,
    pub result: IrOperand,
    pub result_type: IrType,
}

impl IrInstruction for FieldAccess {
    fn operands(&self) -> Vec<&IrOperand> {
        vec![&self.instance]
    }

    fn operands_mut(&mut self) -> Vec<&mut IrOperand> {
        vec![&mut self.instance]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn result_name(&self) -> &str {
        match &self.result {
            IrOperand::Variable(name) => name,
            _ => panic!("Field access result should be a variable"),
        }
    }

    fn is_side_effect(&self) -> bool {
        true
    }

    fn result_type(&self) -> IrType {
        todo!()
    }
}

fn main() -> Result<(), Error> {
    let ast = vec![
        // Example AST nodes
        (
            AstDecl::Fn((
                AstFunction {
                    body: vec![
                        (
                            AstDecl::Type(AstTypedIdentifier {
                                name: ("MyType".to_string(), Span::default()),
                                ty: (
                                    AstType {
                                        name: "int".to_string(),
                                        generic_params: vec![],
                                    },
                                    Span::default(),
                                ),
                            }),
                            Span::default(),
                        ),
                        (
                            AstDecl::Let(
                                ("x".to_string(), Span::default()),
                                (AstExpr::Value(AstValue::Int(42)), Span::default()),
                                Some((
                                    AstType {
                                        name: "MyType".to_string(),
                                        generic_params: vec![],
                                    },
                                    Span::default(),
                                )),
                            ),
                            Span::default(),
                        ),
                        (
                            AstDecl::Return(Some((AstExpr::Var("x".to_string()), Span::default()))),
                            Span::default(),
                        ),
                    ],
                    prototype: (
                        AstPrototype {
                            name: ("main".to_string(), Span::default()),
                            params: vec![AstTypedIdentifier {
                                name: ("y".to_string(), Span::default()),
                                ty: (
                                    AstType {
                                        name: "int".to_string(),
                                        generic_params: vec![],
                                    },
                                    Span::default(),
                                ),
                            }],
                            ty: Some((
                                AstType {
                                    name: "int".to_string(),
                                    generic_params: vec![],
                                },
                                Span::default(),
                            )),
                            is_extern: false,
                            is_pub: false,
                            generic_params: vec![],
                        },
                        Span::default(),
                    ),
                },
                Span::default(),
            )),
            Span::default(),
        ),
        // Add generic ast
        (
            AstDecl::Struct((
                AstStruct {
                    name: "Option".to_string(),
                    generic_params: vec![],
                    fields: vec![
                        AstTypedIdentifier {
                            name: ("some".to_string(), Span::default()),
                            ty: (
                                AstType {
                                    name: "int".to_string(),
                                    generic_params: vec![],
                                },
                                Span::default(),
                            ),
                        },
                        AstTypedIdentifier {
                            name: ("none".to_string(), Span::default()),
                            ty: (
                                AstType {
                                    name: "String".to_string(),
                                    generic_params: vec![],
                                },
                                Span::default(),
                            ),
                        },
                    ],
                    type_aliases: vec![],
                    methods: vec![],
                    protocols: vec![],
                },
                Span::default(),
            )),
            Span::default(),
        ),
        // Create a function with a generic
        // (
        //     AstDecl::Fn((
        //         AstFunction {
        //             body: vec![(
        //                 AstDecl::Return(Some((AstExpr::Var("y".to_string()), Span::default()))),
        //                 Span::default(),
        //             )],
        //             prototype: (
        //                 AstPrototype {
        //                     name: "test".to_string(),
        //                     params: vec![AstTypedIdentifier {
        //                         name: ("y".to_string(), Span::default()),
        //                         ty: (
        //                             AstType {
        //                                 name: "F".to_string(),
        //                                 generic_params: vec![],
        //                             },
        //                             Span::default(),
        //                         ),
        //                     }],
        //                     ty: Some((
        //                         AstType {
        //                             name: "F".to_string(),
        //                             generic_params: vec![],
        //                         },
        //                         Span::default(),
        //                     )),
        //                     is_extern: false,
        //                     is_pub: false,
        //                     generic_params: vec![("F".to_string(), Span::default())],
        //                 },
        //                 Span::default(),
        //             ),
        //         },
        //         Span::default(),
        //     )),
        //     Span::default(),
        // ),
        // Declare the struct inside a function
        (
            AstDecl::Fn((
                AstFunction {
                    body: vec![
                        // (
                        //     AstDecl::Expr((
                        //         AstExpr::FnCall(
                        //             "test".to_string(),
                        //             vec![(
                        //                 AstType {
                        //                     name: "int".to_string(),
                        //                     generic_params: vec![],
                        //                 },
                        //                 Span::default(),
                        //             )],
                        //             vec![(AstExpr::Value(AstValue::Int(42)), Span::default())],
                        //         ),
                        //         Span::default(),
                        //     )),
                        //     Span::default(),
                        // ),
                        (
                            AstDecl::Expr((
                                AstExpr::StructInstantiation(
                                    ("Option".to_string(), Span::default()),
                                    vec![(
                                        AstType {
                                            name: "int".to_string(),
                                            generic_params: vec![],
                                        },
                                        Span::default(),
                                    )],
                                    vec![
                                        (
                                            ("some".to_string(), Span::default()),
                                            (AstExpr::Value(AstValue::Int(42)), Span::default()),
                                        ),
                                        (
                                            ("none".to_string(), Span::default()),
                                            (
                                                AstExpr::Value(AstValue::Str("".to_string())),
                                                Span::default(),
                                            ),
                                        ),
                                    ],
                                ),
                                Span::default(),
                            )),
                            Span::default(),
                        ),
                    ],
                    prototype: (
                        AstPrototype {
                            name: ("main".to_string(), Span::default()),
                            params: vec![],
                            ty: None,
                            is_extern: false,
                            is_pub: false,
                            generic_params: vec![],
                        },
                        Span::default(),
                    ),
                },
                Span::default(),
            )),
            Span::default(),
        ),
    ];

    let mut compiler = IrCompiler::new();
    compiler.compile(&ast)?;

    // Print the resulting IR (you may want to implement a proper IR printer)
    println!("{:#?}", compiler);

    Ok(())
}
