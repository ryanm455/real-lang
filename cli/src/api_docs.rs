//! Public source signatures, captured before the loader mangles module names.
use std::{collections::BTreeMap, fmt::Write};

use syntax::{
    ast::{GenericBounds, GenericParameter, ParamMode, Prototype, Stmt, StmtKind},
    modules::declaration,
    ty::{TypeId, TypeKind},
    type_provider::TypeStorage,
};

#[derive(Default)]
pub(super) struct ApiDocs {
    // None represents the entry, distinct from an imported module named entry.
    modules: BTreeMap<Option<String>, Vec<(String, String)>>,
}

impl ApiDocs {
    pub fn record(&mut self, module: Option<&str>, statements: &[Stmt], types: &TypeStorage) {
        let rendered = statements
            .iter()
            .filter_map(|statement| {
                let (name, public) = declaration(statement)?;
                public.then(|| (name.to_string(), declaration_text(statement, types)))
            })
            .collect::<Vec<_>>();
        if !rendered.is_empty() {
            self.modules
                .entry(module.map(str::to_owned))
                .or_default()
                .extend(rendered);
        }
    }

    pub fn render(self) -> String {
        let mut out = String::from("# Real API\n");
        if self.modules.is_empty() {
            out.push_str("\nNo public declarations.\n");
        }
        for (module, mut declarations) in self.modules {
            if let Some(module) = module {
                let _ = writeln!(out, "\n## Module `{module}`");
            } else {
                out.push_str("\n## Entry point\n");
            }
            declarations.sort_unstable();
            for (name, declaration) in declarations {
                let _ = writeln!(out, "\n### `{name}`\n\n```real-lang\n{declaration}\n```");
            }
        }
        out
    }
}

fn joined<T: ToString>(items: impl IntoIterator<Item = T>, sep: &str) -> String {
    items
        .into_iter()
        .map(|item| item.to_string())
        .collect::<Vec<_>>()
        .join(sep)
}

fn type_list(types: &TypeStorage, ids: &[TypeId]) -> String {
    joined(ids.iter().map(|id| type_text(types, *id)), ", ")
}

fn type_text(types: &TypeStorage, id: TypeId) -> String {
    match types.get(id) {
        TypeKind::Named(name) => name.to_string(),
        TypeKind::Nil => "Nil".into(),
        TypeKind::Access(parent, name) => format!("{}.{name}", type_text(types, *parent)),
        TypeKind::GenericInstance(parent, args) => {
            format!("{}<{}>", type_text(types, *parent), type_list(types, args))
        }
        TypeKind::Callable(args, result) => {
            format!(
                "fn({}) -> {}",
                type_list(types, args),
                type_text(types, *result)
            )
        }
        TypeKind::Tuple(items) => {
            let comma = if items.len() == 1 { "," } else { "" };
            format!("({}{comma})", type_list(types, items))
        }
        // No resolved types, synthetic IDs or machine intrinsics belong in
        // public source docs. This capture occurs on parsed user source only.
        _ => "_".into(),
    }
}

fn bounds_text(bounds: &GenericBounds, types: &TypeStorage) -> String {
    joined(
        bounds.protocols.iter().map(|ty| type_text(types, ty.get_id())),
        " + ",
    )
}

fn generic_params(params: Option<&[GenericParameter]>, types: &TypeStorage) -> String {
    let Some(params) = params.filter(|params| !params.is_empty()) else {
        return String::new();
    };
    let parts = params.iter().map(|(name, bounds)| {
        let mut part = name.to_string();
        if !bounds.protocols.is_empty() {
            let _ = write!(part, ": {}", bounds_text(bounds, types));
        }
        part.push_str(&generic_params(Some(&bounds.associated), types));
        part
    });
    format!("<{}>", joined(parts, ", "))
}

fn signature(proto: &Prototype, types: &TypeStorage) -> String {
    let mut text = String::new();
    for (flag, kw) in [
        (proto.is_pub, "pub "),
        (proto.is_extern, "extern "),
        (proto.is_static, "static "),
    ] {
        if flag {
            text.push_str(kw);
        }
    }
    let args = proto.args.iter().zip(&proto.modes).map(|((name, ty), mode)| {
        let mode = match mode {
            ParamMode::Borrow => "",
            ParamMode::Mutate => "mut ",
            ParamMode::Consume => "consuming ",
        };
        format!("{mode}{name}: {}", type_text(types, ty.get_id()))
    });
    let _ = write!(
        text,
        "fn {}{}({})",
        proto.name,
        generic_params(proto.generic_params.as_deref(), types),
        joined(args, ", ")
    );
    if !matches!(proto.ty.get_kind(types), TypeKind::Nil) {
        let _ = write!(text, " -> {}", type_text(types, proto.ty.get_id()));
    }
    text
}

fn alias(
    name: impl std::fmt::Display,
    ty: TypeId,
    params: &[symbols::interner::Symbol],
    types: &TypeStorage,
) -> String {
    let params = if params.is_empty() {
        String::new()
    } else {
        format!("<{}>", joined(params, ", "))
    };
    format!("pub type {name}{params} = {};", type_text(types, ty))
}

fn write_pub_methods(text: &mut String, methods: &[Stmt], indent: &str, types: &TypeStorage) {
    for method in methods {
        if let StmtKind::Fn(f) = &method.kind
            && f.borrow().prototype.is_pub
        {
            let _ = writeln!(text, "{indent}{};", signature(&f.borrow().prototype, types));
        }
    }
}

fn declaration_text(stmt: &Stmt, types: &TypeStorage) -> String {
    match &stmt.kind {
        StmtKind::Fn(function) => format!("{};", signature(&function.borrow().prototype, types)),
        StmtKind::Prototype(proto) => format!("{};", signature(&proto.borrow(), types)),
        StmtKind::Type(_, (name, ty), params) => alias(name, ty.get_id(), params, types),
        StmtKind::Protocol(protocol) => {
            let mut text = format!("pub protocol {} {{\n", protocol.name);
            for name in &protocol.associated_types {
                let _ = writeln!(text, "    type {name};");
            }
            for method in &protocol.methods {
                let _ = writeln!(text, "    {};", signature(&method.borrow(), types));
            }
            text.push('}');
            text
        }
        StmtKind::Struct(composite) => {
            let params = generic_params(composite.generic_params.as_deref(), types);
            if !composite.cases.is_empty() {
                let mut text = format!("pub enum {}{params} {{\n", composite.name);
                for case in &composite.cases {
                    let payload = composite.body.iter().find_map(|stmt| match stmt.kind {
                        StmtKind::VarDecl(name, _, ty, _) if name == *case => {
                            Some(type_text(types, ty.get_id()))
                        }
                        _ => None,
                    });
                    if let Some(payload) = payload {
                        let _ = writeln!(text, "    case {case}({payload});");
                    } else {
                        let _ = writeln!(text, "    case {case};");
                    }
                }
                text.push('}');
                return text;
            }
            let mut text = format!("pub struct {}{params}", composite.name);
            if !composite.conformances.is_empty() {
                let _ = write!(text, ": {}", joined(&composite.conformances, ", "));
            }
            text.push_str(" {\n");
            for member in &composite.body {
                match &member.kind {
                    StmtKind::Fn(_) => {
                        write_pub_methods(&mut text, std::slice::from_ref(member), "    ", types);
                    }
                    StmtKind::Type(true, (name, ty), params) => {
                        let _ = writeln!(text, "    {}", alias(name, ty.get_id(), params, types));
                    }
                    StmtKind::VarDecl(name, mutable, ty, _) => {
                        let mode = if *mutable { "mut " } else { "" };
                        let _ = writeln!(
                            text,
                            "    let {mode}{name}: {};",
                            type_text(types, ty.get_id())
                        );
                    }
                    _ => {}
                }
            }
            for condition in &composite.conditional {
                let _ = writeln!(
                    text,
                    "    impl {} where {}: {} {{",
                    condition.protocol,
                    condition.parameter,
                    bounds_text(&condition.bounds, types)
                );
                write_pub_methods(&mut text, &condition.methods, "        ", types);
                text.push_str("    }\n");
            }
            text.push('}');
            text
        }
        _ => unreachable!("only public source declarations are rendered"),
    }
}
