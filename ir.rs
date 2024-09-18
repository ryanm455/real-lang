use std::{cell::RefCell, collections::HashMap, mem::take};

use chumsky::error::Simple;

use crate::{
    parser::{
        AstDecl, AstExpr, AstFunction, AstProtocolBody, AstPrototype, AstStruct, AstStructBody,
        AstType, AstValue, BinOp, UnaryOp,
    },
    Spanned,
};

// TODO! Ok so work on using the spanned to pretty print the errors instead of panicking cos ong its getting out of hand

#[derive(Debug, Clone, Default)]
pub struct IrBlock {
    pub instructions: Vec<IrInstruction>,
    pub label: String,
    pub break_label: Option<String>,
    pub continue_label: Option<String>,
}

impl IrBlock {
    pub fn new(label: String) -> Self {
        Self {
            label,
            ..Default::default()
        }
    }

    pub fn push(&mut self, instruction: IrInstruction) {
        self.instructions.push(instruction);
    }

    pub fn set_break_label(&mut self, label: impl Into<String>) {
        self.break_label = Some(label.into());
    }

    pub fn set_continue_label(&mut self, label: impl Into<String>) {
        self.continue_label = Some(label.into());
    }
}
#[derive(Debug, Clone)]
pub enum IrExprKind {
    Array(Vec<IrExpr>),
    Value(AstValue),
    Load(String),
    UnaryOp(UnaryOp, Box<IrExpr>),
    BinOp(Box<IrExpr>, BinOp, Box<IrExpr>),
    FnCall(String, Vec<IrExpr>),
    Index(Box<IrExpr>, Box<IrExpr>),
    Cast(Box<IrExpr>, IrType),
    Struct {
        name: String,
        fields: HashMap<String, IrExpr>,
    },
    FieldAccess(Box<IrExpr>, String),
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
}

#[derive(Debug, Clone)]
pub enum IrInstruction {
    Store(String, IrExpr),
    Return(Option<IrExpr>),
    Branch(IrExpr, String, String),
    Jump(String),
    GetElementPtr(String, String, Vec<IrExpr>),
    BitCast(IrExpr, IrType),
    Phi(String, Vec<(String, String)>),
}

#[derive(Debug, Clone)]
pub struct IrVariable {
    pub name: String,
    pub ty: IrType,
    pub internal_code: usize,
}

#[derive(Debug, Clone, Default)]
pub struct IrPrototype {
    pub name: String,
    pub params: Vec<IrVariable>,
    pub return_type: IrType,
}

impl IrPrototype {
    pub fn new(name: impl Into<String>, params: Vec<IrVariable>, return_type: IrType) -> Self {
        Self {
            name: name.into(),
            params,
            return_type,
        }
    }
}

impl PartialEq for IrPrototype {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.params.len() == other.params.len()
            && self
                .params
                .iter()
                .zip(other.params.iter())
                .all(|(a, b)| a.ty == b.ty)
    }
}

#[derive(Debug, Clone, Default)]
pub struct IrFunction {
    pub prototype: IrPrototype,
    pub body: Vec<IrBlock>,
    pub locals: HashMap<String, IrVariable>,
    pub entry_block: Option<String>,
    pub internal_code: usize,
}

impl IrFunction {
    pub fn new(
        prototype: IrPrototype,
        locals: HashMap<String, IrVariable>,
        internal_code: usize,
    ) -> Self {
        Self {
            prototype,
            internal_code,
            locals,
            ..Default::default()
        }
    }

    pub fn add_block(&mut self, block: IrBlock) {
        self.body.push(block);
    }
}

#[derive(Debug, Clone)]
pub struct IrStruct {
    pub name: String,
    pub fields: HashMap<String, IrType>,
    pub methods: HashMap<String, String>,
}

#[derive(Debug, Clone, Default)]
pub struct Protocol {
    pub name: String,
    pub prototypes: HashMap<String, Spanned<AstPrototype>>,
    pub variables: HashMap<String, IrVariable>,
    pub type_alias: HashMap<String, Option<IrType>>,
}

impl Protocol {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn merge(&mut self, other: &Protocol) {
        for (name, proto) in &other.prototypes {
            if let Some(old_proto) = self.prototypes.insert(name.clone(), proto.clone()) {
                // check if prototypes have the same signature
                if old_proto == *proto {
                    panic!("Protocol method {} has conflicting signatures", name);
                }
            }
        }

        for (name, var) in &other.variables {
            if let Some(old_var) = self.add_variable(var.clone()) {
                // check if prototypes have the same signature
                if old_var.ty != var.ty {
                    panic!("Protocol method {} has conflicting signatures", name);
                }
            }
        }
    }

    pub fn add_prototype(&mut self, proto: Spanned<AstPrototype>) {
        self.prototypes.insert(proto.0.fn_name.clone(), proto);
    }

    pub fn add_variable(&mut self, var: IrVariable) -> Option<IrVariable> {
        self.variables.insert(var.name.clone(), var)
    }

    pub fn add_type_alias(&mut self, name: impl Into<String>, ty: Option<IrType>) {
        self.type_alias.insert(name.into(), ty);
    }
}

#[derive(Debug, Clone)]
pub struct IrGlobal {
    pub name: String,
    pub ty: IrType,
    pub value: Option<IrExpr>,
}

#[derive(Debug, Clone)]
pub struct IrImport {
    pub module: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct IrExtern {
    pub name: String,
    pub ty: IrType,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum IrType {
    #[default]
    Void,
    RawPointer,
    Word,
    Float(FloatPrecision),
    Int(IntType),
    Struct(String, Vec<IrType>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum FloatPrecision {
    IEEE32,
    IEEE64,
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

#[derive(Debug, Clone)]
pub struct KnownTypeInfo<T> {
    pub ast: Spanned<T>,
    pub known_types: HashMap<String, IrType>,
}

impl IrType {
    pub fn is_float(&self) -> bool {
        matches!(self, IrType::Float(_))
    }

    pub fn is_int(&self) -> bool {
        matches!(self, IrType::Int(_))
    }
}

#[derive(Debug, Default)]
pub struct IR {
    // add separate fields for unresolved functions, structs, etc so that they are compiled when the type information is known
    pub functions: HashMap<String, IrFunction>,
    pub globals: HashMap<String, IrGlobal>,
    pub imports: HashMap<String, IrImport>,
    pub externs: HashMap<String, IrExtern>,
    pub structs: HashMap<String, IrStruct>,
    pub type_alias: HashMap<String, IrType>,

    generic_functions: HashMap<String, KnownTypeInfo<AstFunction>>,
    generic_structs: HashMap<String, KnownTypeInfo<AstStruct>>,
    generic_type_alias: HashMap<String, KnownTypeInfo<AstType>>,

    protocols: HashMap<String, Protocol>, // protocols are all dealt with in the processing of ir, thus do not need to be exposed
    current_function: Option<IrFunction>,
    temp_counter: RefCell<u32>,
}

impl IR {
    pub fn new() -> Self {
        Self {
            current_function: None,
            temp_counter: RefCell::new(0),
            ..Default::default()
        }
    }

    pub fn add_function(&mut self, name: impl Into<String>, function: IrFunction) {
        self.functions.insert(name.into(), function);
    }

    pub fn add_global(&mut self, name: impl Into<String>, global: IrGlobal) {
        self.globals.insert(name.into(), global);
    }

    pub fn add_struct(&mut self, name: impl Into<String>, r#struct: IrStruct) {
        self.structs.insert(name.into(), r#struct);
    }

    pub fn add_import(&mut self, name: impl Into<String>, import: IrImport) {
        self.imports.insert(name.into(), import);
    }

    pub fn add_extern(&mut self, name: impl Into<String>, extern_func: IrExtern) {
        self.externs.insert(name.into(), extern_func);
    }

    pub fn add_type_alias(&mut self, name: impl Into<String>, ty: IrType) {
        self.type_alias.insert(name.into(), ty);
    }

    pub fn add_protocol(&mut self, name: impl Into<String>, protocol: Protocol) {
        self.protocols.insert(name.into(), protocol);
    }
}

impl IR {
    pub fn convert(&mut self, ast: &Vec<Spanned<AstDecl>>) -> Result<Self, Simple<String>> {
        for (decl, _) in ast {
            self.convert_decl(decl)?;
        }

        Ok(take(self))
    }

    pub fn finalize_block(&mut self, block: IrBlock) {
        self.current_function.as_mut().unwrap().add_block(block);
    }

    pub fn finalize_function(&mut self, full_name: impl Into<String>) {
        if let Some(mut function) = self.current_function.take() {
            // Ensure that the entry block is first
            function
                .body
                .sort_by_key(|block| !block.label.eq(function.entry_block.as_ref().unwrap()));

            self.add_function(full_name, function);
        }
    }

    fn convert_decl(&mut self, decl: &AstDecl) -> Result<(), Simple<String>> {
        match decl {
            AstDecl::Fn(f) => {
                self.convert_function(
                    &f.0.prototype.0.fn_name,
                    &KnownTypeInfo {
                        ast: f.clone(),
                        known_types: HashMap::new(),
                    },
                )?;
                Ok(())
            }
            AstDecl::Prototype(p) => {
                self.convert_prototype(p)?;
                Ok(())
            }
            AstDecl::Import(module, name) => Ok(self.convert_import(module, name)),
            AstDecl::Struct(s) => Ok(self.convert_struct(s)?),
            AstDecl::Protocol {
                name,
                protocol_body,
            } => Ok(self.convert_protocol(name, protocol_body)),
            AstDecl::Type(name, ty) => Ok(self.convert_type_alias(name, ty)),
            _ => todo!(),
        }
    }

    fn convert_type_alias(&mut self, name: &Spanned<String>, ty: &Spanned<AstType>) {
        self.add_type_alias(name.0.clone(), self.convert_type(&ty.0));
    }

    fn convert_protocol(&mut self, name: &String, body: &Vec<Spanned<AstProtocolBody>>) {
        let mut protocol_ir = Protocol::new(name.clone());

        for (item, _) in body {
            match item {
                AstProtocolBody::Let((var_name, _), (var_type, _)) => {
                    let ir_type = self.convert_type(var_type);
                    let var = IrVariable {
                        name: var_name.clone(),
                        ty: ir_type,
                        internal_code: self.new_internal_code(),
                    };
                    protocol_ir.add_variable(var);
                }
                AstProtocolBody::Proto(proto) => {
                    protocol_ir.add_prototype(proto.clone());
                }
                AstProtocolBody::Type((name, _), (ty, _)) => {
                    let ir_type = self.convert_type(ty);
                    protocol_ir.add_type_alias(name.clone(), Some(ir_type));
                }
            }
        }

        self.add_protocol(name, protocol_ir);
    }

    fn convert_struct_body(
        &mut self,
        ast_struct: &Spanned<AstStruct>,
    ) -> Result<
        (
            HashMap<String, IrType>,
            HashMap<String, IrType>,
            HashMap<String, Spanned<AstFunction>>,
        ),
        Simple<String>,
    > {
        let mut uncompiled_functions: HashMap<String, Spanned<AstFunction>> = HashMap::new();
        let mut prototypes: HashMap<String, AstPrototype> = HashMap::new();

        let mut fields: HashMap<String, IrType> = HashMap::new();
        let mut types: HashMap<String, IrType> = HashMap::new();

        for (decl, span) in &ast_struct.0.struct_body {
            // decl is either the function method or the struct field
            match decl {
                AstStructBody::Fn(f) => {
                    let proto = &f.0.prototype.0;
                    uncompiled_functions.insert(proto.fn_name.clone(), f.clone());
                    prototypes.insert(proto.fn_name.clone(), proto.clone());
                }
                AstStructBody::Let((name, _), (ty, _)) => {
                    fields.insert(name.clone(), self.convert_type(&ty));
                }
                AstStructBody::Type((name, _), ty) => {
                    types.insert(name.clone(), self.convert_type(&ty.0));
                }
            };
        }

        for (protocol_ty, span) in ast_struct.0.protocols.iter() {
            let protocol_ty = self.convert_type(&protocol_ty);
            if let IrType::Struct(protocol_name, _) = protocol_ty {
                let protocol_ir = self
                    .protocols
                    .get(&protocol_name)
                    .ok_or(Simple::<String>::custom(span.clone(), "Protocol not found"))?;

                for (name, var) in &protocol_ir.variables {
                    let field = fields.get(name).ok_or(Simple::<String>::custom(
                        span.clone(),
                        "You have to implement all protocol fields",
                    ))?;
                    if field != &var.ty {
                        return Err(Simple::<String>::custom(
                            span.clone(),
                            "Field type mismatch",
                        ));
                    }
                }

                for (name, proto) in &protocol_ir.prototypes {
                    if &proto.0
                        != prototypes.get(name).ok_or(Simple::<String>::custom(
                            span.clone(),
                            "You have to implement all protocol methods",
                        ))?
                    {
                        println!("Prototypes: {:?}, {:?}", proto, prototypes.get(name));
                        println!("Prototype mismatch but ong its fine");
                    }

                    for (name, ty) in &protocol_ir.type_alias {
                        if ty.is_none() {
                            if types.get(name).is_none() {
                                return Err(Simple::<String>::custom(
                                    span.clone(),
                                    "You have to implement all protocol type aliases",
                                ));
                            }
                        } else {
                            let ty = ty.as_ref().unwrap();
                            if let Some(t) = types.get(name)
                                && t != ty
                            {
                                return Err(Simple::<String>::custom(
                                    span.clone(),
                                    "Type alias type mismatch",
                                ));
                            }

                            types.insert(name.clone(), ty.clone());
                        }
                    }
                }
            }
        }

        Ok((fields, types, uncompiled_functions))
    }

    fn compile_type(&mut self, ty: &IrType, known_types: &HashMap<String, IrType>) -> IrType {
        match ty {
            IrType::Struct(name, generic_params) => {
                if let Some(ty) = known_types.get(name) {
                    return ty.clone();
                }

                return IrType::Struct(
                    name.clone(),
                    generic_params
                        .iter()
                        .map(|t| self.compile_type(t, known_types))
                        .collect(),
                );
            }
            _ => ty.clone(),
        }
    }

    fn compile_struct(
        &mut self,
        ast_struct: &KnownTypeInfo<AstStruct>,
        known_types: HashMap<String, IrType>,
    ) -> Result<usize, Simple<String>> {
        let (fields, types, uncompiled_functions) = self.convert_struct_body(&ast_struct.ast)?;

        let known_types = types
            .into_iter()
            .map(|(name, ty)| (name, self.compile_type(&ty, &known_types)))
            .collect::<HashMap<String, IrType>>();

        let mut methods = HashMap::new();
        for (name, func) in uncompiled_functions {
            let full_name = format!("{}::{}", ast_struct.ast.0.name, name);
            self.convert_function(
                &full_name,
                &KnownTypeInfo {
                    ast: func,
                    known_types: known_types.clone(),
                },
            )?;
            methods.insert(name, full_name);
        }

        let ir_struct = IrStruct {
            name: ast_struct.ast.0.name.clone(),
            fields: fields.into_iter().collect(),
            methods: methods.into_iter().collect(),
        };

        self.add_struct(ast_struct.ast.0.name.clone(), ir_struct);

        Ok(self.new_internal_code())
    }

    fn convert_struct(&mut self, ast_struct: &Spanned<AstStruct>) -> Result<(), Simple<String>> {
        let known_type_info = KnownTypeInfo {
            ast: ast_struct.clone(),
            known_types: HashMap::new(),
        };

        if ast_struct.0.generic_params.len() > 0 {
            // we need to store the struct for later compilation
            self.generic_structs
                .insert(ast_struct.0.name.clone(), known_type_info);
        } else {
            // no type params so we can go ahead and compile the struct
            self.compile_struct(&known_type_info, HashMap::new())?;
        }

        Ok(())
    }

    fn compile_function(
        &mut self,
        full_name: &String,
        ast_func: &KnownTypeInfo<AstFunction>,
    ) -> Result<(usize, IrType), Simple<String>> {
        let proto = &ast_func.ast.0.prototype.0;
        let return_type = proto
            .ty
            .as_ref()
            .map(|(t, _)| self.convert_type(&t))
            .unwrap_or(IrType::Void);

        let params = proto
            .args
            .iter()
            .map(|((name, _), (ty, _))| IrVariable {
                name: name.to_string(),
                ty: self.convert_type(&ty),
                internal_code: self.new_internal_code(),
            })
            .collect::<Vec<IrVariable>>();

        // add params as locals
        let mut locals = HashMap::new();
        for param in &params {
            locals.insert(param.name.clone(), param.clone());
        }

        let prototype = IrPrototype::new(proto.fn_name.to_string(), params, return_type.clone());

        let mut entry_block = IrBlock::new("entry_block".to_string());

        let func_internal_code = self.new_internal_code();
        self.current_function = Some(IrFunction::new(prototype, locals, func_internal_code));
        self.current_function.as_mut().unwrap().entry_block = Some(entry_block.label.clone());

        for stmt in ast_func.ast.0.body.iter() {
            if let Some(b) = self.convert_statement(&mut entry_block, &stmt)? {
                self.finalize_block(entry_block);
                entry_block = b;
            }
        }

        self.finalize_block(entry_block);

        // Finalize the function and ensure blocks are ordered correctly
        self.finalize_function(proto.fn_name.clone());

        Ok((func_internal_code, return_type))
    }

    fn convert_function(
        &mut self,
        full_name: &String,
        ast_func: &KnownTypeInfo<AstFunction>,
    ) -> Result<(), Simple<String>> {
        if ast_func.ast.0.prototype.0.generic_params.len() > 0 {
            // we need to store the function for later compilation
            self.generic_functions
                .insert(full_name.clone(), ast_func.clone());
        } else {
            // no type params so we can go ahead and compile the function
            self.compile_function(full_name, &ast_func)?;
        }

        Ok(())
    }

    fn convert_prototype(
        &mut self,
        (proto, _): &Spanned<AstPrototype>,
    ) -> Result<IrPrototype, Simple<String>> {
        let return_type = proto
            .ty
            .as_ref()
            .map(|(t, _)| self.convert_type(t))
            .unwrap_or(IrType::Void);

        let params = proto
            .args
            .iter()
            .map(|((name, _), (ty, _))| IrVariable {
                name: name.clone(),
                ty: self.convert_type(ty),
                internal_code: self.new_internal_code(),
            })
            .collect();

        Ok(IrPrototype::new(proto.fn_name.clone(), params, return_type))
    }

    fn convert_import(&mut self, module: &Spanned<Vec<String>>, name: &String) {
        let module_path = module.0.join("::");
        self.add_import(
            name,
            IrImport {
                module: module_path,
                name: name.to_string(),
            },
        );
    }

    fn convert_statement(
        &mut self,
        block: &mut IrBlock,
        (stmt, span): &Spanned<AstDecl>,
    ) -> Result<Option<IrBlock>, Simple<String>> {
        match stmt {
            AstDecl::Let(name, expr, ty) => {
                self.convert_let(block, name, expr, ty)?;
                Ok(None)
            }
            AstDecl::Return(expr) => {
                self.convert_return(block, expr)?;
                Ok(None)
            }
            AstDecl::Expr(expr) => {
                self.convert_expr(expr)?;
                Ok(None)
            }
            AstDecl::If { cond, body, r#else } => {
                Ok(Some(self.convert_if(block, cond, body, r#else)?))
            }
            AstDecl::While(cond, body) => Ok(Some(self.convert_while(block, cond, body)?)),
            AstDecl::For {
                init,
                cond,
                inc,
                body,
            } => Ok(Some(self.convert_for(block, init, cond, inc, body)?)),
            AstDecl::Assign(lhs, rhs) => {
                let rhs = self.convert_expr(rhs)?;
                block.push(IrInstruction::Store(
                    if let AstExpr::Var(str) = &lhs.0 {
                        str.clone()
                    } else {
                        todo!()
                    },
                    rhs,
                ));
                Ok(None)
            }
            AstDecl::Block(_) => todo!(),
            AstDecl::Else(_) => todo!(),
            AstDecl::Break => {
                block.push(IrInstruction::Jump(block.break_label.clone().ok_or(
                    Simple::<String>::custom(span.clone(), "Cannot break in this context."),
                )?));
                Ok(None)
            }
            AstDecl::Continue => {
                block.push(IrInstruction::Jump(block.continue_label.clone().ok_or(
                    Simple::<String>::custom(span.clone(), "Cannot continue in this context."),
                )?));
                Ok(None)
            }
            AstDecl::Prototype(_) => Err(Simple::<String>::custom(
                span.clone(),
                "Prototype cannot be placed there",
            )),
            AstDecl::Fn(_) => Err(Simple::<String>::custom(
                span.clone(),
                "Function cannot be placed there",
            )),
            AstDecl::Import(_, _) => Err(Simple::<String>::custom(
                span.clone(),
                "Import cannot be placed there",
            )),
            AstDecl::Struct { .. } => Err(Simple::<String>::custom(
                span.clone(),
                "Stucts cannot be placed there",
            )),
            _ => todo!(),
        }
    }

    fn convert_for(
        &mut self,
        block: &mut IrBlock,
        init: &Spanned<AstDecl>,
        cond: &Spanned<AstExpr>,
        inc: &Spanned<AstDecl>,
        body: &AstDecl,
    ) -> Result<IrBlock, Simple<String>> {
        if let Some(b) = self.convert_statement(block, init)? {
            self.finalize_block(block.clone());
            *block = b;
        }

        let mut cond_block = IrBlock::new(self.new_temp("for_cond"));
        let mut body_block = IrBlock::new(self.new_temp("for_body"));
        let end_block = IrBlock::new(self.new_temp("for_end"));

        body_block.set_break_label(end_block.label.clone());
        body_block.set_continue_label(body_block.label.clone());

        block.push(IrInstruction::Jump(cond_block.label.clone()));

        // Condition
        let cond_temp = self.convert_expr(cond)?;
        cond_block.push(IrInstruction::Branch(
            cond_temp,
            body_block.label.clone(),
            end_block.label.clone(),
        ));

        // Body
        if let AstDecl::Block(stmts) = body {
            for stmt in stmts {
                if let Some(b) = self.convert_statement(&mut body_block, stmt)? {
                    self.finalize_block(body_block);
                    body_block = b;
                }
            }
        }

        // Increment
        self.convert_statement(&mut body_block, &inc)?;
        body_block.push(IrInstruction::Jump(cond_block.label.clone()));

        self.finalize_block(cond_block);
        self.finalize_block(body_block);

        Ok(end_block)
    }

    fn convert_let(
        &mut self,
        block: &mut IrBlock,
        (name, _): &Spanned<String>,
        expr: &Spanned<AstExpr>,
        ty: &Option<Spanned<AstType>>,
    ) -> Result<(), Simple<String>> {
        if self.current_function.is_none() {
            return Ok(());
        }

        let ir_type = ty
            .as_ref()
            .map(|(t, _)| self.convert_type(&t))
            .expect("Type not found for variable - will add auto in future");

        let internal_code = self.new_internal_code();
        self.current_function.as_mut().unwrap().locals.insert(
            name.clone(),
            IrVariable {
                ty: ir_type.clone(),
                name: name.clone(),
                internal_code,
            },
        );

        let compiled_expr = self.convert_expr(expr)?;
        block.push(IrInstruction::Store(name.clone(), compiled_expr));
        Ok(())
    }

    fn convert_return(
        &mut self,
        block: &mut IrBlock,
        expr: &Option<Spanned<AstExpr>>,
    ) -> Result<(), Simple<String>> {
        if self.current_function.is_none() {
            return Ok(());
        }

        let compiled_expr = expr.as_ref().map(|e| self.convert_expr(e)).transpose()?;
        block.push(IrInstruction::Return(compiled_expr.clone()));
        Ok(())
    }

    fn convert_if(
        &mut self,
        block: &mut IrBlock,
        cond: &Spanned<AstExpr>,
        body: &AstDecl,
        else_branch: &Option<AstDecl>,
    ) -> Result<IrBlock, Simple<String>> {
        let mut then_block = IrBlock::new(self.new_temp("then"));
        let mut else_block = IrBlock::new(self.new_temp("else"));
        let end_block = IrBlock::new(self.new_temp("endif"));

        let cond_temp = self.convert_expr(cond)?;

        block.push(IrInstruction::Branch(
            cond_temp,
            then_block.label.clone(),
            else_block.label.clone(),
        ));

        // Then branch
        if let AstDecl::Block(stmts) = body {
            for stmt in stmts {
                if let Some(b) = self.convert_statement(&mut then_block, stmt)? {
                    self.finalize_block(then_block);
                    then_block = b;
                }
            }
        }
        then_block.push(IrInstruction::Jump(end_block.label.clone()));

        // Else branch
        if let Some(AstDecl::Block(stmts)) = else_branch {
            for stmt in stmts {
                if let Some(b) = self.convert_statement(&mut else_block, stmt)? {
                    self.finalize_block(else_block);
                    else_block = b;
                }
            }
        }
        else_block.push(IrInstruction::Jump(end_block.label.clone()));

        self.finalize_block(then_block);
        self.finalize_block(else_block);

        Ok(end_block)
    }

    fn convert_while(
        &mut self,
        block: &mut IrBlock,
        cond: &Spanned<AstExpr>,
        body: &AstDecl,
    ) -> Result<IrBlock, Simple<String>> {
        let mut cond_block = IrBlock::new(self.new_temp("while_cond"));
        let mut body_block = IrBlock::new(self.new_temp("while_body"));
        let end_block = IrBlock::new(self.new_temp("while_end"));

        body_block.set_break_label(end_block.label.clone());
        body_block.set_continue_label(cond_block.label.clone());

        block.push(IrInstruction::Jump(cond_block.label.clone()));

        // Condition
        let cond_temp = self.convert_expr(cond)?;
        cond_block.push(IrInstruction::Branch(
            cond_temp,
            body_block.label.clone(),
            end_block.label.clone(),
        ));

        // Body
        if let AstDecl::Block(stmts) = body {
            for stmt in stmts {
                println!("Stmt: {:?}", stmt);
                if let Some(b) = self.convert_statement(&mut body_block, stmt)? {
                    self.finalize_block(body_block);
                    body_block = b;
                }
            }
        }
        body_block.push(IrInstruction::Jump(cond_block.label.clone()));

        self.finalize_block(cond_block);
        self.finalize_block(body_block);

        Ok(end_block)
    }

    fn convert_expr(&mut self, (expr, span): &Spanned<AstExpr>) -> Result<IrExpr, Simple<String>> {
        match expr {
            AstExpr::Value(value) => {
                Ok(IrExpr::new(IrType::Void, IrExprKind::Value(value.clone())))
            }
            AstExpr::Var(name) => {
                println!("var name {:?}", name);
                println!(
                    "locals: {:?}",
                    self.current_function.as_ref().unwrap().locals
                );
                let var = self
                    .current_function
                    .as_ref()
                    .unwrap()
                    .locals
                    .get(name)
                    .ok_or(Simple::<String>::custom(
                        span.clone(),
                        "Variable not found in current function",
                    ))?;

                Ok(IrExpr::new(
                    var.ty.clone(),
                    IrExprKind::Load(name.to_string()),
                ))
            }
            AstExpr::BinOp(lhs, op, rhs) => {
                let lhs = self.convert_expr(&lhs)?;
                let rhs = self.convert_expr(&rhs)?;

                println!("lhs: {:?}, rhs: {:?}", lhs, rhs);

                if lhs.ty != rhs.ty {
                    return Err(Simple::<String>::custom(
                        span.clone(),
                        "Type mismatch in binary operation",
                    ));
                }

                Ok(IrExpr::new(
                    IrType::Void, // TODO! infer type
                    IrExprKind::BinOp(Box::new(lhs), op.clone(), Box::new(rhs)),
                ))
            }
            AstExpr::FnCall(name, known_types, args) => {
                if let Some(compiled_func) = self.functions.get(name) {
                    if compiled_func.prototype.params.len() != args.len() {
                        return Err(Simple::<String>::custom(
                            span.clone(),
                            "Function call argument count mismatch",
                        ));
                    }

                    let ret_type = compiled_func.prototype.return_type.clone();

                    Ok(args
                        .iter()
                        .map(|f| self.convert_expr(f))
                        .collect::<Result<Vec<_>, _>>()
                        .map(|converted_args| {
                            IrExpr::new(
                                ret_type,
                                IrExprKind::FnCall(name.to_string(), converted_args),
                            )
                        })?)
                } else {
                    let uncompiled_func = self
                        .generic_functions
                        .get(name)
                        .ok_or(Simple::<String>::custom(span.clone(), "Function not found"))?
                        .clone();

                    let known_types = uncompiled_func
                        .ast
                        .0
                        .prototype
                        .0
                        .generic_params
                        .iter()
                        .zip(known_types.iter())
                        .map(|((name, _), (ty, _))| {
                            (
                                name.clone(),
                                self.convert_and_compile_type(ty, &HashMap::new()),
                            )
                        })
                        .collect::<HashMap<String, IrType>>();

                    let ast_func = KnownTypeInfo {
                        ast: uncompiled_func.ast.clone(),
                        known_types,
                    };
                    let (internal_code, ret_ty) = self.compile_function(name, &uncompiled_func)?;
                    Ok(IrExpr::new(
                        ret_ty,
                        IrExprKind::FnCall(
                            name.to_string(),
                            args.iter().map(|f| self.convert_expr(f).unwrap()).collect(),
                        ),
                    ))
                }
            }
            AstExpr::Array(elements) => {
                todo!("Implement array expression");
                // let ir_elements: Vec<IrExpr> =
                //     elements.iter().map(|e| self.convert_expr(e)).collect();
                // IrExpr::Array(ir_elements)
            }
            AstExpr::UnaryOp(op, expr) => {
                Ok(IrExpr::new(
                    IrType::Void, // TODO! infer type
                    IrExprKind::UnaryOp(op.clone(), Box::new(self.convert_expr(expr)?)),
                ))
            }
            AstExpr::Index(arr, idx) => {
                let ty = todo!();
                Ok(IrExpr::new(
                    ty,
                    IrExprKind::Index(
                        Box::new(self.convert_expr(arr)?),
                        Box::new(self.convert_expr(idx)?),
                    ),
                ))
            }
            AstExpr::Access(expr, field) => {
                // Implement struct field access
                let lhs = self.convert_expr(expr)?;

                println!("lhs: {:?}", lhs.ty);

                if let IrType::Struct(ref name, ref generic_params) = lhs.ty {
                    if let AstExpr::Var(field) = field.0.clone() {
                        let struct_ir = self
                            .structs
                            .get(name)
                            .ok_or(Simple::<String>::custom(span.clone(), "Struct not found"))?;

                        if let Some(field_ty) = struct_ir.fields.get(&field) {
                            Ok(IrExpr::new(
                                field_ty.clone(),
                                IrExprKind::FieldAccess(Box::new(lhs), field.clone()),
                            ))
                        } else {
                            Err(Simple::<String>::custom(
                                span.clone(),
                                "Field not found in struct",
                            ))
                        }
                    } else if let AstExpr::FnCall(ref method, ref generic_params, ref args) = field.0.clone() {
                        let struct_ir = self
                            .structs
                            .get(name)
                            .ok_or(Simple::<String>::custom(span.clone(), "Struct not found"))?
                            .clone();

                        let method_name = struct_ir
                            .methods
                            .get(method)
                            .ok_or(Simple::<String>::custom(span.clone(), "Method not found"))?;

                        let method_ir =
                            self.functions
                                .get(method_name)
                                .ok_or(Simple::<String>::custom(
                                    span.clone(),
                                    "Method not compiled",
                                ))?;

                        if method_ir.prototype.params.len() != args.len() {
                            return Err(Simple::<String>::custom(
                                span.clone(),
                                "Method call argument count mismatch",
                            ));
                        }

                        let ret_type = method_ir.prototype.return_type.clone();

                        Ok(args
                            .iter()
                            .map(|f| self.convert_expr(f))
                            .collect::<Result<Vec<_>, _>>()
                            .map(|converted_args| {
                                IrExpr::new(
                                    ret_type,
                                    IrExprKind::FnCall(method_name.to_string(), converted_args),
                                )
                            })?)
                    } else {
                        Err(Simple::<String>::custom(
                            span.clone(),
                            "Cannot access field on non-struct type",
                        ))
                    }
                } else {
                    Err(Simple::<String>::custom(
                        span.clone(),
                        "Cannot access field on non-struct type",
                    ))
                }
            }
            AstExpr::Ternary { cond, then, r#else } => {
                // Implement ternary operator
                let cond_expr = self.convert_expr(cond)?;
                let then_expr = self.convert_expr(then)?;
                let else_expr = self.convert_expr(r#else)?;

                // let result_type = self.infer_type(&then.0);
                let temp_var = self.new_temp("ternary");

                let then_block = IrBlock::new(self.new_temp("then"));
                let else_block = IrBlock::new(self.new_temp("else"));
                let merge_block = IrBlock::new(self.new_temp("merge"));

                self.current_function
                    .as_mut()
                    .unwrap()
                    .add_block(then_block.clone());
                self.current_function
                    .as_mut()
                    .unwrap()
                    .add_block(else_block.clone());

                // Implement the ternary logic using blocks and phi instruction
                todo!("Implement ternary operator using blocks and phi instruction")
            }
            AstExpr::StructInstantiation(name, generic_params, fields) => {
                let ir_type = self.convert_type(&AstType {
                    name: name.0.clone(),
                    params: generic_params.clone(),
                });

                let mut field_values = HashMap::new();
                for (field, value) in fields {
                    field_values.insert(field.0.clone(), self.convert_expr(value)?);
                }

                Ok(IrExpr::new(
                    ir_type,
                    IrExprKind::Struct {
                        name: name.0.clone(),
                        fields: field_values,
                    },
                ))
            }
        }
    }

    fn convert_and_compile_type(
        &mut self,
        ty: &AstType,
        known_types: &HashMap<String, IrType>,
    ) -> IrType {
        self.compile_type(&self.convert_type(ty), known_types)
    }

    fn convert_type(&self, ty: &AstType) -> IrType {
        match ty.name.as_str() {
            "Void" => IrType::Void,
            "RawPointer" => IrType::RawPointer,
            "Word" => IrType::Word,
            "FPIEEE32" => IrType::Float(FloatPrecision::IEEE32),
            "FPIEEE64" => IrType::Float(FloatPrecision::IEEE64),
            "RawInt1" => IrType::Int(IntType::Signed(IntSize::Bits1)),
            "RawInt8" => IrType::Int(IntType::Signed(IntSize::Bits8)),
            "RawInt16" => IrType::Int(IntType::Signed(IntSize::Bits16)),
            "RawInt32" => IrType::Int(IntType::Signed(IntSize::Bits32)),
            "RawInt64" => IrType::Int(IntType::Signed(IntSize::Bits64)),
            "RawUInt1" => IrType::Int(IntType::Unsigned(IntSize::Bits1)),
            "RawUInt8" => IrType::Int(IntType::Unsigned(IntSize::Bits8)),
            "RawUInt16" => IrType::Int(IntType::Unsigned(IntSize::Bits16)),
            "RawUInt32" => IrType::Int(IntType::Unsigned(IntSize::Bits32)),
            "RawUInt64" => IrType::Int(IntType::Unsigned(IntSize::Bits64)),
            _ => IrType::Struct(
                ty.name.to_string(),
                ty.params.iter().map(|t| self.convert_type(&t.0)).collect(),
            ),
        }
    }

    fn new_internal_code(&self) -> usize {
        let mut counter = self.temp_counter.borrow_mut();
        *counter += 1;
        counter.clone() as usize
    }

    fn new_temp(&self, prefix: &str) -> String {
        let mut counter = self.temp_counter.borrow_mut();
        *counter += 1;
        format!("%{}{}", prefix, *counter)
    }
}
