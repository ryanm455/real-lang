use crate::{
    FloatPrecision, IntSize, IntType, IrFunction, IrLiteral, IrStruct, IrType, SymbolKind,
    SymbolTable,
};
use std::collections::HashMap;
use syntax::{
    parser::{self, AstExpr, AstType, AstValue},
    Error, Spanned,
};

#[derive(Debug)]
pub struct TypeChecker;

impl TypeChecker {
    pub fn new() -> Self {
        Self
    }

    fn check_literal_conformance(
        &self,
        literal: &IrLiteral,
        expected: &IrType,
        structs: &HashMap<String, IrStruct>,
        expr: &Spanned<AstExpr>,
    ) -> Result<IrType, Error> {
        match (literal, expected) {
            (IrLiteral::IntLiteral, IrType::Int(_))
            | (IrLiteral::BoolLiteral, IrType::Int(IntType::Unsigned(IntSize::Bits1))) => {
                Ok(expected.clone())
            }
            (_, IrType::Literal(expected_literal))
                if literal == expected_literal
                    || (matches!(literal, IrLiteral::IntLiteral | IrLiteral::BoolLiteral)
                        && matches!(
                            expected_literal,
                            IrLiteral::IntLiteral | IrLiteral::BoolLiteral
                        )) =>
            {
                Ok(expected.clone())
            }
            (_, IrType::Struct(name, _)) => {
                if let Some(struct_def) = structs.get(name) {
                    for protocol in &struct_def.protocols {
                        match (literal, protocol.as_str()) {
                            (IrLiteral::BoolLiteral, "ExpressibleByBooleanLiteral") => {
                                if let Some(IrType::Int(_)) = struct_def.fields.values().next() {
                                    return Ok(expected.clone());
                                }
                            }
                            (IrLiteral::IntLiteral, "ExpressibleByIntegerLiteral") => {
                                return Ok(expected.clone())
                            }
                            _ => {}
                        }
                    }
                }
                Err(Error::custom(
                    expr.1.clone(),
                    format!(
                        "Literal type {:?} cannot be assigned to {:?}",
                        literal, expected
                    ),
                ))
            }
            _ => Err(Error::custom(
                expr.1.clone(),
                format!(
                    "Literal type {:?} cannot be assigned to {:?}",
                    literal, expected
                ),
            )),
        }
    }

    pub fn check_expr(
        &mut self,
        symbol_table: &SymbolTable,
        structs: &HashMap<String, IrStruct>,
        functions: &HashMap<String, IrFunction>,
        expr: &Spanned<AstExpr>,
    ) -> Result<IrType, Error> {
        match &expr.0 {
            AstExpr::Value(value) => {
                let value_type = self.value_type(value);
                if let IrType::Literal(literal) = &value_type {
                    self.check_literal_conformance(literal, &value_type, structs, expr)
                } else {
                    Ok(value_type)
                }
            }
            AstExpr::BinOp(lhs, _, rhs) => {
                let lhs_type = self.check_expr(symbol_table, structs, functions, lhs)?;
                let rhs_type = self.check_expr(symbol_table, structs, functions, rhs)?;
                if lhs_type != rhs_type {
                    if let IrType::Literal(lit) = &lhs_type {
                        self.check_literal_conformance(lit, &rhs_type, structs, expr)?;
                    } else if let IrType::Literal(lit) = &rhs_type {
                        self.check_literal_conformance(lit, &lhs_type, structs, expr)?;
                    } else {
                        return Err(Error::custom(
                            expr.1.clone(),
                            "Type mismatch in binary operation.".to_string(),
                        ));
                    }
                }
                Ok(lhs_type)
            }
            AstExpr::Call(callable, _, args) => {
                let function_name =
                    match self.check_expr(symbol_table, structs, functions, &callable)? {
                        IrType::Function(name) => name,
                        _ => {
                            return Err(Error::custom(
                                expr.1.clone(),
                                "Expression is not callable.".to_string(),
                            ))
                        }
                    };
                let func = functions
                    .get(&function_name)
                    .ok_or_else(|| Error::custom(expr.1.clone(), "Callable is undefined"))?;
                if func.params.len() != args.len() {
                    return Err(Error::custom(
                        expr.1.clone(),
                        format!(
                            "Incorrect number of arguments for call expected {}, got {}",
                            func.params.len(),
                            args.len()
                        ),
                    ));
                }
                for (param, arg) in func.params.iter().zip(args.iter()) {
                    let arg_type = self.check_expr(symbol_table, structs, functions, arg)?;
                    let arg_type = if let IrType::Literal(literal) = &arg_type {
                        self.check_literal_conformance(literal, &param.ty, structs, expr)?
                    } else {
                        arg_type
                    };
                    
                    if arg_type != param.ty {
                        return Err(Error::custom(
                            expr.1.clone(),
                            format!(
                                "Type mismatch in function call: expected {:?}, got {:?}",
                                param.ty, arg_type
                            ),
                        ));
                    }
                }
                Ok(func.return_type.clone())
            }
            AstExpr::StructInstantiation(struct_name, generics, fields) => {
                let struct_def = structs.get(&struct_name.0).ok_or_else(|| {
                    Error::custom(
                        expr.1.clone(),
                        format!("Struct '{}' is undefined", struct_name.0),
                    )
                })?;
                if struct_def.fields.len() != fields.len() {
                    return Err(Error::custom(expr.1.clone(), format!("Incorrect number of fields for struct instantiation expected {}, got {}", struct_def.fields.len(), fields.len())));
                }
                for (field, value) in fields.iter() {
                    let struct_field_ty = struct_def
                        .fields
                        .iter()
                        .find(|f| *f.0 == *field.0)
                        .ok_or_else(|| {
                            Error::custom(
                                expr.1.clone(),
                                format!("Field '{}' is not defined in struct", field.0),
                            )
                        })?
                        .1;
                    let value_type = self.check_expr(symbol_table, structs, functions, value)?;
                    if value_type != *struct_field_ty {
                        if let IrType::Literal(literal) = &value_type {
                            self.check_literal_conformance(
                                literal,
                                &struct_field_ty,
                                structs,
                                expr,
                            )?;
                        } else {
                            return Err(Error::custom(expr.1.clone(), format!("Type mismatch in struct instantiation: expected {:?}, got {:?}", struct_field_ty, value_type)));
                        }
                    }
                }
                Ok(IrType::Struct(
                    struct_name.0.clone(),
                    generics
                        .iter()
                        .map(|p| self.convert_type(p, symbol_table).unwrap())
                        .collect(),
                ))
            }
            AstExpr::UnaryOp(op, expr) => {
                let expr_type = self.check_expr(symbol_table, structs, functions, expr)?;
                match op {
                    parser::UnaryOp::Neg | parser::UnaryOp::Pos
                        if matches!(expr_type, IrType::Int(_) | IrType::Float(_)) =>
                    {
                        Ok(expr_type)
                    }
                    parser::UnaryOp::Not
                        if matches!(expr_type, IrType::Int(IntType::Unsigned(IntSize::Bits1))) =>
                    {
                        Ok(expr_type)
                    }
                    _ => Err(Error::custom(
                        expr.1.clone(),
                        "Invalid unary operation for given type".to_string(),
                    )),
                }
            }
            AstExpr::Access(lhs, field) => {
                if let IrType::Struct(name, _) =
                    self.check_expr(symbol_table, structs, functions, lhs)?
                {
                    let struct_def = structs
                        .get(&name)
                        .ok_or_else(|| Error::custom(expr.1.clone(), name.clone()))?;
                    struct_def
                        .fields
                        .get(&field.0)
                        .cloned()
                        .or_else(|| {
                            struct_def
                                .methods
                                .contains(&field.0)
                                .then(|| IrType::Function(format!("{}::{}", name, field.0.clone())))
                        })
                        .ok_or_else(|| {
                            Error::custom(
                                expr.1.clone(),
                                format!("Unknown field/method {} in struct {}", field.0, name),
                            )
                        })
                } else {
                    Err(Error::custom(
                        expr.1.clone(),
                        "Access operator can only be applied to struct types".to_string(),
                    ))
                }
            }
            AstExpr::Var(name) => symbol_table
                .lookup(name)
                .map(|var| match var {
                    SymbolKind::Variable(var) => var.ty.clone(),
                    SymbolKind::Function(func) => IrType::Function(func.clone()),
                    SymbolKind::Struct(struct_name) => IrType::Struct(struct_name.clone(), vec![]),
                    _ => todo!("Implement type checking for other symbol kinds"),
                })
                .ok_or_else(|| {
                    Error::custom(expr.1.clone(), format!("Undefined variable: {}", name))
                }),
            i => {
                println!("{:?}", i);
                todo!("Implement type checking for other expression types")
            }
        }
    }

    pub fn convert_type(
        &self,
        (ast_type, span): &Spanned<AstType>,
        symbol_table: &SymbolTable,
    ) -> Result<IrType, Error> {
        match ast_type.name.as_str() {
            "Void" => Ok(IrType::Void),
            "RawPointer" => Ok(IrType::RawPointer),
            "Word" => Ok(IrType::Word),
            "FPIEEE32" => Ok(IrType::Float(FloatPrecision::IEEE32)),
            "FPIEEE64" => Ok(IrType::Float(FloatPrecision::IEEE64)),
            "RawInt1" => Ok(IrType::Int(IntType::Signed(IntSize::Bits1))),
            "RawInt8" => Ok(IrType::Int(IntType::Signed(IntSize::Bits8))),
            "RawInt16" => Ok(IrType::Int(IntType::Signed(IntSize::Bits16))),
            "RawInt32" => Ok(IrType::Int(IntType::Signed(IntSize::Bits32))),
            "RawInt64" => Ok(IrType::Int(IntType::Signed(IntSize::Bits64))),
            "RawUInt1" => Ok(IrType::Int(IntType::Unsigned(IntSize::Bits1))),
            "RawUInt8" => Ok(IrType::Int(IntType::Unsigned(IntSize::Bits8))),
            "RawUInt16" => Ok(IrType::Int(IntType::Unsigned(IntSize::Bits16))),
            "RawUInt32" => Ok(IrType::Int(IntType::Unsigned(IntSize::Bits32))),
            "RawUInt64" => Ok(IrType::Int(IntType::Unsigned(IntSize::Bits64))),
            "BooleanLiteralType" => Ok(IrType::Literal(IrLiteral::BoolLiteral)),
            "IntLiteralType" => Ok(IrType::Literal(IrLiteral::IntLiteral)),
            "StringLiteralType" => Ok(IrType::Literal(IrLiteral::StrLiteral)),
            "CharLiteralType" => Ok(IrType::Literal(IrLiteral::CharLiteral)),
            _ => match symbol_table.lookup(ast_type.name.clone()).ok_or_else(|| {
                Error::custom(
                    span.clone(),
                    format!("Undefined variable: {}", ast_type.name),
                )
            })? {
                SymbolKind::Type(ty) => Ok(ty.clone()),
                SymbolKind::Function(func) => Err(Error::custom(
                    span.clone(),
                    format!("Expected type, got function {:?}", func),
                )),
                SymbolKind::Struct(struct_name) => Ok(IrType::Struct(
                    struct_name.to_string(),
                    ast_type
                        .generic_params
                        .iter()
                        .map(|p| self.convert_type(p, symbol_table).unwrap())
                        .collect(),
                )),
                SymbolKind::Variable(_) => Err(Error::custom(
                    span.clone(),
                    "Expected type, got variable".to_string(),
                )),
            },
        }
    }

    fn value_type(&self, value: &AstValue) -> IrType {
        match value {
            AstValue::Int(_) => IrType::Literal(IrLiteral::IntLiteral),
            AstValue::Float(_) => IrType::Float(FloatPrecision::IEEE64),
            AstValue::Bool(_) => IrType::Literal(IrLiteral::BoolLiteral),
            AstValue::Str(_) => IrType::Literal(IrLiteral::StrLiteral),
            AstValue::Char(_) => IrType::Literal(IrLiteral::CharLiteral),
        }
    }
}
