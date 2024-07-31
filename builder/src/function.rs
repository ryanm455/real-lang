use core::fmt;

use crate::{r#type::Type, utils::indent, Block, Expr};

#[derive(Clone)]
pub struct FunctionArg {
    name: String,
    ty: Type,
}

#[derive(Clone)]
pub struct Function {
    name: String,
    ty: Type,
    args: Vec<FunctionArg>,
    body: Option<Block>,
    is_extern: bool,
}

impl FunctionArg {
    pub fn new(name: String, ty: Type) -> Self {
        Self { name, ty }
    }

    pub fn to_expr(&self) -> Expr {
        Expr::Variable {
            name: self.name.clone(),
            ty: Some(self.ty.clone()),
        }
    }
}

impl Function {
    pub fn new(name: String, ty: Type) -> Self {
        Self {
            name,
            args: Vec::new(),
            body: None,
            ty,
            is_extern: false,
        }
    }

    pub fn set_extern(&mut self, is_extern: bool) {
        self.is_extern = is_extern;
    }

    pub fn is_extern(&self) -> bool {
        self.is_extern
    }

    pub fn get_type(&self) -> &Type {
        &self.ty
    }

    pub fn get_name(&self) -> &str {
        &self.name
    }

    pub fn push_arg(&mut self, arg: FunctionArg) {
        self.args.push(arg);
    }

    pub fn arg_len(&self) -> usize {
        self.args.len()
    }

    pub fn set_body(&mut self, body: Block) {
        self.body = Some(body);
    }

    pub fn get_body(&self) -> Option<&Block> {
        self.body.as_ref()
    }
}

impl fmt::Display for FunctionArg {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} {}", self.ty, self.name)
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.is_extern {
            write!(f, "extern ")?;
        }
        write!(f, "{} {}(", self.ty, self.name)?;

        for (i, arg) in self.args.iter().enumerate() {
            if i != 0 {
                write!(f, ", ")?;
            }
            write!(f, "{}", arg)?;
        }

        if self.is_extern {
            write!(f, ");")?;
        } else {
            write!(
                f,
                ") {{\n{}\n}}",
                indent(self.body.as_ref().unwrap().to_string())
            )?;
        }

        Ok(())
    }
}
