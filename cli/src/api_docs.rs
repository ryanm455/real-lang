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

fn type_text(types: &TypeStorage, id: TypeId) -> String {
    match types.get(id) {
        TypeKind::Named(name) => name.to_string(),
        TypeKind::Nil => "Nil".into(),
        TypeKind::Access(parent, name) => format!("{}.{name}", type_text(types, *parent)),
        TypeKind::Array(item) => format!("Array<{}>", type_text(types, *item)),
        TypeKind::GenericInstance(parent, args) => {
            let parent = type_text(types, *parent);
            let args = args
                .iter()
                .map(|arg| type_text(types, *arg))
                .collect::<Vec<_>>();
            format!("{parent}<{}>", args.join(", "))
        }
        TypeKind::Callable(args, result) => {
            let args = args
                .iter()
                .map(|arg| type_text(types, *arg))
                .collect::<Vec<_>>();
            format!("fn({}) -> {}", args.join(", "), type_text(types, *result))
        }
        TypeKind::Tuple(items) => {
            let items = items
                .iter()
                .map(|item| type_text(types, *item))
                .collect::<Vec<_>>();
            let comma = if items.len() == 1 { "," } else { "" };
            format!("({}{comma})", items.join(", "))
        }
        // No resolved types, synthetic IDs or machine intrinsics belong in
        // public source docs. This capture occurs on parsed user source only.
        _ => "_".into(),
    }
}

fn bounds_text(bounds: &GenericBounds, types: &TypeStorage) -> String {
    bounds
        .protocols
        .iter()
        .map(|ty| type_text(types, ty.get_id()))
        .collect::<Vec<_>>()
        .join(" + ")
}

fn generic_params(params: Option<&[GenericParameter]>, types: &TypeStorage) -> String {
    if let Some(params) = params.filter(|params| !params.is_empty()) {
        let parts = params
            .iter()
            .map(|(name, bounds)| {
                let mut part = name.to_string();
                if !bounds.protocols.is_empty() {
                    let _ = write!(part, ": {}", bounds_text(bounds, types));
                }
                part.push_str(&generic_params(Some(&bounds.associated), types));
                part
            })
            .collect::<Vec<_>>();
        format!("<{}>", parts.join(", "))
    } else {
        String::new()
    }
}

fn signature(proto: &Prototype, types: &TypeStorage) -> String {
    let mut text = String::new();
    if proto.is_pub {
        text.push_str("pub ");
    }
    if proto.is_extern {
        text.push_str("extern ");
    }
    if proto.is_static {
        text.push_str("static ");
    }
    let _ = write!(
        text,
        "fn {}{}(",
        proto.name,
        generic_params(proto.generic_params.as_deref(), types)
    );
    let args = proto
        .args
        .iter()
        .zip(&proto.modes)
        .map(|((name, ty), mode)| {
            let mode = match mode {
                ParamMode::Borrow => "",
                ParamMode::Mutate => "mut ",
                ParamMode::Consume => "consuming ",
            };
            format!("{mode}{name}: {}", type_text(types, ty.get_id()))
        })
        .collect::<Vec<_>>();
    text.push_str(&args.join(", "));
    text.push(')');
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
        format!(
            "<{}>",
            params
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    format!("pub type {name}{params} = {};", type_text(types, ty))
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
                let _ = write!(
                    text,
                    ": {}",
                    composite
                        .conformances
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            text.push_str(" {\n");
            for member in &composite.body {
                match &member.kind {
                    StmtKind::Fn(function) if function.borrow().prototype.is_pub => {
                        let _ = writeln!(
                            text,
                            "    {};",
                            signature(&function.borrow().prototype, types)
                        );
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
                for method in &condition.methods {
                    if let StmtKind::Fn(f) = &method.kind
                        && f.borrow().prototype.is_pub
                    {
                        let _ =
                            writeln!(text, "        {};", signature(&f.borrow().prototype, types));
                    }
                }
                text.push_str("    }\n");
            }
            text.push('}');
            text
        }
        _ => unreachable!("only public source declarations are rendered"),
    }
}
