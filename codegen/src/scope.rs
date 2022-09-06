use std::collections::HashMap;

use inkwell::{
    module,
    types::FunctionType,
    values::{FunctionValue, PointerValue},
};
use syntax::Span;

use crate::{compiler::Error, mangle};

pub struct Scope<'a> {
    global_variables: HashMap<String, PointerValue<'a>>,
    variables: HashMap<String, PointerValue<'a>>,
    functions: HashMap<String, String>, // functions here as well as lambda functions may be added one day
    fn_value: Option<FunctionValue<'a>>,
}

impl<'a> Scope<'a> {
    pub fn fn_value(&self) -> FunctionValue<'a> {
        self.fn_value.unwrap()
    }

    pub fn add_global_variable(&mut self, var_name: String, val: PointerValue<'a>) {
        self.global_variables.insert(var_name, val);
    }

    pub fn add_variable(&mut self, var_name: String, val: PointerValue<'a>) {
        self.variables.insert(var_name, val);
    }

    pub fn add_function(
        &mut self,
        module: &module::Module<'a>,
        fn_name: &String,
        fn_ty: FunctionType<'a>,
        is_extern: bool,
        is_root_module: bool,
        span: &Span,
    ) -> Result<FunctionValue<'a>, Error> {
        let mangled_name = if !is_extern && !(is_root_module && fn_name == "main") {
            mangle::mangle_fn(fn_name.to_string())
        } else {
            fn_name.to_string()
        };

        if self.functions.contains_key(fn_name) {
            return Err(Error {
                msg: format!("Duplicate function declaration '{}'!", fn_name),
                span: span.clone(),
            });
        }

        self.functions.insert(fn_name.to_string(), mangled_name.to_string());

        let r#fn = module.add_function(&mangled_name, fn_ty, None);

        self.new_function(r#fn);

        Ok(r#fn)
    }

    pub fn get_mangled_fn_name(&self, fn_name: &String) -> String {
        self.functions.get(fn_name).unwrap().clone()
    }

    pub fn get_variable(&self, var_name: &str, span: &Span) -> Result<PointerValue<'a>, Error> {
        if let Some(var) = self.variables.get(var_name) {
            Ok(*var)
        } else if let Some(var) = self.global_variables.get(var_name) {
            Ok(*var)
        } else {
            Err(Error {
                msg: format!("Variable {} is not defined", var_name),
                span: span.clone(),
            })
        }
    }

    pub fn get_function(
        &self,
        module: &module::Module<'a>,
        fn_name: &String,
    ) -> Option<FunctionValue<'a>> {
        let fn_name = self.functions.get(fn_name).unwrap_or(fn_name);

        module.get_function(fn_name)
    }

    pub fn new_function(&mut self, fn_value: FunctionValue<'a>) {
        self.fn_value = Some(fn_value);
    }

    pub fn new() -> Self {
        Scope {
            variables: HashMap::new(),
            global_variables: HashMap::new(),
            functions: HashMap::new(),
            fn_value: None,
        }
    }
}
