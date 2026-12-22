//! Conservative x86-64 Linux System V C aggregate classification.
//! This does not change Real's internal pointer-and-destination convention.
use super::*;
use errors::SimpleSpan;
use syntax::ast::{ParamMode, Prototype};

#[derive(Clone)]
pub(crate) struct ForeignAbi {
    pub(crate) params: Vec<Option<RegisterAggregate>>,
    pub(crate) result: Option<RegisterAggregate>,
}

#[derive(Clone)]
pub(crate) struct RegisterAggregate {
    pub(crate) lanes: Vec<Lane>,
}

#[derive(Clone)]
pub(crate) struct Lane {
    pub(crate) offset: u32,
    pub(crate) ty: Type,
    pub(crate) fields: Vec<Field>,
}

#[derive(Clone)]
pub(crate) struct Field {
    pub(crate) offset: u32,
    pub(crate) ty: Type,
}

fn unsupported(span: SimpleSpan, reason: &str) -> Located<CodegenError> {
    Located::new(
        CodegenError::UnsupportedOperation {
            message: format!("Aggregate values in extern signatures: {reason}"),
        },
        span,
    )
}

impl ForeignAbi {
    pub(crate) fn for_prototype(
        proto: &Prototype,
        layouts: &mut Layouts,
        store: &TypeStorage,
    ) -> Result<Option<Self>, Located<CodegenError>> {
        let result = layouts.get(&proto.ty, store)?;
        let result = classify_value(&proto.ty, &result, store)?;
        let mut params = Vec::with_capacity(proto.args.len());
        let mut integer = 0;
        let mut sse = 0;
        for ((_, ty), mode) in proto.args.iter().zip(&proto.modes) {
            let layout = layouts.value(ty, store)?;
            let class = classify_value(ty, &layout, store)?;
            if let Some(aggregate) = &class {
                if *mode != ParamMode::Borrow {
                    return Err(unsupported(
                        ty.span,
                        "C aggregate parameters must be passed by value",
                    ));
                }
                let sse_lanes = aggregate
                    .lanes
                    .iter()
                    .filter(|lane| lane.ty == types::F64)
                    .count();
                let integer_lanes = aggregate.lanes.len() - sse_lanes;
                // A register shortage for either class makes the whole C record
                // a stack argument. Do not silently split it across locations.
                if (integer_lanes != 0 && integer + integer_lanes > 6)
                    || (sse_lanes != 0 && sse + sse_lanes > 8)
                {
                    return Err(unsupported(
                        ty.span,
                        "stack aggregate arguments are not supported",
                    ));
                }
                integer += integer_lanes;
                sse += sse_lanes;
            } else if layout.scalar == Some(types::F64) && *mode != ParamMode::Mutate {
                sse += 1;
            } else {
                integer += 1;
            }
            params.push(class);
        }

        if result.is_none() && params.iter().all(Option::is_none) {
            return Ok(None);
        }
        Ok(Some(Self { params, result }))
    }
}

fn classify_value(
    ty: &ty::Type,
    layout: &Layout,
    store: &TypeStorage,
) -> Result<Option<RegisterAggregate>, Located<CodegenError>> {
    if store.requires_drop(*ty) || layout.has_buffers {
        return Err(unsupported(
            ty.span,
            "values with ownership or destructors cannot cross the C ABI",
        ));
    }
    if !layout.cases.is_empty() {
        return Err(unsupported(ty.span, "tagged enum layout is not a C record"));
    }
    if contains_callable(ty.get_id(), store) {
        return Err(unsupported(
            ty.span,
            "Real function values cannot cross the C ABI",
        ));
    }
    // A user record can flatten internally to a primitive while remaining a
    // C aggregate. In particular, other targets need not pass a one-double
    // record in the same register class as a bare double.
    let primitive = match ty.get_kind(store) {
        TypeKind::Builtin(_) | TypeKind::Nil => true,
        TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => {
            matches!(def.borrow().name.as_str(), "Int" | "Bool" | "Float")
        }
        _ => false,
    };
    if primitive {
        return Ok(None);
    }
    if !cfg!(all(
        target_arch = "x86_64",
        target_os = "linux",
        target_pointer_width = "64"
    )) {
        return Err(unsupported(
            ty.span,
            "only x86-64 Linux System V aggregate calls are supported",
        ));
    }
    if layout.size > 16 || layout.align > 8 {
        return Err(unsupported(
            ty.span,
            "only naturally aligned records of up to 16 bytes are supported",
        ));
    }

    let mut leaves = Vec::new();
    if !collect_fields(layout, 0, &mut leaves) {
        return Err(unsupported(
            ty.span,
            "expected a nonempty record or tuple of Int, Bool or Float leaves",
        ));
    }
    let mut lanes = vec![];
    for offset in (0..layout.size).step_by(8) {
        let fields: Vec<_> = leaves
            .iter()
            .filter(|f| f.offset / 8 == offset / 8)
            .cloned()
            .collect();
        let repr = match fields.as_slice() {
            [] => return Err(unsupported(ty.span, "an empty ABI lane is not supported")),
            [Field { ty, .. }] if *ty == types::F64 => types::F64,
            _ if fields.iter().all(|f| f.ty.is_int()) => types::I64,
            // An aligned scalar double takes a full lane. No vector,
            // x87 or cross-lane field enters this restricted classifier.
            _ => return Err(unsupported(ty.span, "mixed or unsupported ABI lane")),
        };
        lanes.push(Lane {
            offset,
            ty: repr,
            fields,
        });
    }
    Ok(Some(RegisterAggregate { lanes }))
}

// A pointer-sized Real callable does not describe a C callable ABI.
fn contains_callable(id: ty::TypeId, store: &TypeStorage) -> bool {
    match store.get(id) {
        TypeKind::Callable(..) | TypeKind::Function(..) => true,
        TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => def
            .borrow()
            .fields
            .iter()
            .any(|(_, ty, _)| contains_callable(ty.get_id(), store)),
        TypeKind::Tuple(items) => items.iter().any(|id| contains_callable(*id, store)),
        _ => false,
    }
}

fn collect_fields(layout: &Layout, offset: u32, out: &mut Vec<Field>) -> bool {
    if layout.has_buffers
        || !layout.cases.is_empty()
        || !offset.is_multiple_of(u32::from(layout.align))
    {
        return false;
    }
    if let Some(ty) = layout.scalar {
        if !matches!(ty, types::I8 | types::I64 | types::F64) || offset % 8 + ty.bytes() > 8 {
            return false;
        }
        out.push(Field { offset, ty });
        return true;
    }
    !layout.fields.is_empty()
        && layout
            .fields
            .iter()
            .all(|(_, field_offset, field)| collect_fields(field, offset + field_offset, out))
}
