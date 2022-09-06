use std::collections::HashMap;

use inkwell::{module, values::GlobalValue};
use syntax::Expr;

use crate::compiler::ExportedValue;

pub type Module = HashMap<String, ExportedValue>;

pub struct ModuleStore {
    modules: HashMap<String, Module>,
    exports: Module,
}

impl ModuleStore {
    pub fn new() -> Self {
        ModuleStore {
            modules: HashMap::new(),
            exports: HashMap::new(),
        }
    }

    pub fn add_export(&mut self, name: String, value: ExportedValue) -> Result<(), String> {
        if self.exports.get(&name).is_some() {
            return Err("Cannot publicize this as a public variable / function with name already exists in this file.".to_owned());
        }

        self.exports.insert(name, value);

        Ok(())
    }

    pub fn get_exports(&self) -> &Module {
        &self.exports
    }

    pub fn add_module(&mut self, name: String, module: Module) {
        self.modules.insert(name, module);
    }

    pub fn get_module(&self, name: &str) -> Result<&Module, String> {
        self.modules
            .get(name)
            .ok_or(format!("Module {} not found", name))
    }

    pub fn traverse(&self, name: &str, rhs: &Expr) -> Result<&ExportedValue, String> {
        let module = self.get_module(name)?;

        let callee = match rhs {
            Expr::Var(i) => i,
            Expr::FnCall(i, _) => i,
            _ => panic!(),
        };

        module
            .get(callee)
            .ok_or("Function / variable with that name not found in module!".to_string())
    }

    pub fn traverse_fn(&self, name: &str, rhs: &Expr) -> Result<Expr, String> {
        let val = self.traverse(name, rhs)?;

        match val {
            ExportedValue::Fn(f) => Ok(match rhs {
                Expr::FnCall(_, args) => Expr::FnCall(f.to_string(), args.to_vec()),
                _ => panic!(),
            }),
            _ => Err("Not a function".to_string()),
        }
    }

    pub fn traverse_variable<'c>(
        &self,
        module: &module::Module<'c>,
        name: &str,
        rhs: &Expr,
    ) -> Result<GlobalValue<'c>, String> {
        let val = self.traverse(name, rhs)?;

        match val {
            ExportedValue::Var(v) => Ok(module.get_global(v).unwrap()),
            _ => Err("Not a variable".to_string()),
        }
    }
}
