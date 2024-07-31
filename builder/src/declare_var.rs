use core::fmt;

use crate::{r#type::Type, Expr};

#[derive(Clone)]
pub struct DeclareVariable {
    name: String,
    ty: Option<Type>,
    value: Expr,
}

impl DeclareVariable {
    pub fn new(name: String, value: Expr) -> Self {
        Self {
            name,
            ty: None,
            value,
        }
    }

    pub fn set_type(&mut self, ty: Type) {
        self.ty = Some(ty);
    }

    pub fn get_type(&self) -> Option<&Type> {
        self.ty.as_ref()
    }

    pub fn get_value(&self) -> &Expr {
        &self.value
    }

    pub fn get_name(&self) -> &str {
        &self.name
    }

    pub fn to_expr(&self) -> Expr {
        Expr::Variable {
            name: self.name.clone(),
            ty: self.ty.clone(),
        }
    }
}

impl fmt::Display for DeclareVariable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(ty) = &self.ty {
            write!(f, "{}", ty)?;
        } else {
            write!(f, "auto")?;
        }

        write!(f, " {} = {};", self.name, self.value)?;

        Ok(())
    }
}