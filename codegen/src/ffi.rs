//! Conservative x86-64 Linux System V C aggregate classification.
//! This does not change Real's internal pointer-and-destination convention.
use super::*;
use errors::{Diagnostic, SimpleSpan};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    pub(crate) internal_offset: u32,
    pub(crate) abi_offset: u32,
    pub(crate) ty: Type,
}

fn unsupported(span: SimpleSpan, reason: &str) -> Diagnostic {
    crate::unsupported(
        span,
        format!("Aggregate values in extern signatures: {reason}"),
    )
}

impl ForeignAbi {
    pub(crate) fn for_prototype(
        proto: &Prototype,
        layouts: &mut Layouts,
        store: &TypeStorage,
    ) -> Result<Option<Self>, Diagnostic> {
        let result = layouts.get(&proto.ty, store)?;
        let result = classify_value(&proto.ty, &result, store)?;
        let mut params = Vec::with_capacity(proto.params.len());
        let mut integer = 0;
        let mut sse = 0;
        for param in &proto.params {
            let layout = layouts.value(&param.ty, store)?;
            let class = classify_value(&param.ty, &layout, store)?;
            if let Some(aggregate) = &class {
                if param.mode != ParamMode::Borrow {
                    return Err(unsupported(
                        param.ty.span,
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
                        param.ty.span,
                        "stack aggregate arguments are not supported",
                    ));
                }
                integer += integer_lanes;
                sse += sse_lanes;
            } else if layout.scalar == Some(types::F64) && param.mode != ParamMode::Mutate {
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
) -> Result<Option<RegisterAggregate>, Diagnostic> {
    if contains_callable(layout) {
        return Err(unsupported(
            ty.span,
            "Real function values cannot cross the C ABI",
        ));
    }
    if store.requires_drop(*ty) || layout.has_buffers {
        return Err(unsupported(
            ty.span,
            "values with ownership or destructors cannot cross the C ABI",
        ));
    }
    if !layout.cases.is_empty() {
        return Err(unsupported(ty.span, "tagged enum layout is not a C record"));
    }
    // A user record can flatten internally to a primitive while remaining a
    // C aggregate. In particular, other targets need not pass a one-double
    // record in the same register class as a bare double.
    let primitive = match ty.get_kind(store) {
        TypeKind::Builtin(_) | TypeKind::Nil => true,
        TypeKind::Composite(id) => {
            matches!(store.composite(*id).name.as_str(), "Int" | "Bool" | "Float")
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
    let mut leaves = Vec::new();
    let Some((c_size, c_align)) = collect_fields(layout, 0, 0, &mut leaves) else {
        return Err(unsupported(
            ty.span,
            "expected a nonempty record or tuple of Int, Bool or Float leaves",
        ));
    };
    if c_size > 16 || c_align > 8 {
        return Err(unsupported(
            ty.span,
            "only naturally aligned records of up to 16 bytes are supported",
        ));
    }
    let mut lanes = vec![];
    for offset in (0..c_size).step_by(8) {
        let fields: Vec<_> = leaves
            .iter()
            .filter(|f| f.abi_offset / 8 == offset / 8)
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

// A Real callable handle does not describe a C callable ABI.
fn contains_callable(layout: &Layout) -> bool {
    layout.callable
        || layout
            .fields
            .iter()
            .any(|(_, _, field)| contains_callable(field))
}

fn collect_fields(
    layout: &Layout,
    internal_base: u32,
    c_base: u32,
    out: &mut Vec<Field>,
) -> Option<(u32, u8)> {
    if layout.has_buffers
        || !layout.cases.is_empty()
        || !internal_base.is_multiple_of(u32::from(layout.align))
    {
        return None;
    }
    if let Some(ty) = layout.scalar {
        let size = ty.bytes();
        let align = size as u8;
        if !matches!(ty, types::I8 | types::I64 | types::F64)
            || !c_base.is_multiple_of(u32::from(align))
            || c_base % 8 + size > 8
        {
            return None;
        }
        out.push(Field {
            internal_offset: internal_base,
            abi_offset: c_base,
            ty,
        });
        return Some((size, align));
    }
    if layout.fields.is_empty() {
        return None;
    }
    let mut c_cursor = 0u32;
    let mut c_align = 1u8;
    for (_, field_internal_offset, field) in &layout.fields {
        let start = out.len();
        let (child_c_size, child_c_align) = collect_fields(
            field,
            internal_base.checked_add(*field_internal_offset)?,
            0,
            out,
        )?;
        let child_c_offset = c_cursor.checked_next_multiple_of(u32::from(child_c_align))?;
        let shift = c_base.checked_add(child_c_offset)?;
        for leaf in &mut out[start..] {
            leaf.abi_offset = leaf.abi_offset.checked_add(shift)?;
            if leaf.abi_offset % 8 + leaf.ty.bytes() > 8 {
                return None;
            }
        }
        c_cursor = child_c_offset.checked_add(child_c_size)?;
        c_align = c_align.max(child_c_align);
    }
    let c_size = c_cursor.checked_next_multiple_of(u32::from(c_align))?;
    Some((c_size, c_align))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_fields_maps_reordered_internal_offsets_to_c_offsets() {
        let bool_layout = std::rc::Rc::new(Layout::scalar(types::I8));
        let float_layout = std::rc::Rc::new(Layout::scalar(types::F64));
        let flags = std::rc::Rc::new(Layout {
            size: 2,
            align: 1,
            fields: vec![
                (Symbol::intern("a"), 0, bool_layout.clone()),
                (Symbol::intern("b"), 1, bool_layout),
            ],
            ..Layout::default()
        });
        // Real packs `value` (align 8) at internal 0 and `flags` (align 1) at 8,
        // while keeping declaration order `[flags, value]`.
        let reading = Layout {
            size: 16,
            align: 8,
            fields: vec![
                (Symbol::intern("flags"), 8, flags),
                (Symbol::intern("value"), 0, float_layout),
            ],
            ..Layout::default()
        };
        let mut leaves = Vec::new();
        assert_eq!(collect_fields(&reading, 0, 0, &mut leaves), Some((16, 8)));
        assert_eq!(
            leaves,
            vec![
                Field {
                    internal_offset: 8,
                    abi_offset: 0,
                    ty: types::I8,
                },
                Field {
                    internal_offset: 9,
                    abi_offset: 1,
                    ty: types::I8,
                },
                Field {
                    internal_offset: 0,
                    abi_offset: 8,
                    ty: types::F64,
                },
            ]
        );
    }

    #[test]
    fn collect_fields_uses_c_size_for_reordered_record() {
        let bool_layout = std::rc::Rc::new(Layout::scalar(types::I8));
        let int_layout = std::rc::Rc::new(Layout::scalar(types::I64));
        let packed = Layout {
            size: 16,
            align: 8,
            fields: vec![
                (Symbol::intern("a"), 8, bool_layout.clone()),
                (Symbol::intern("b"), 0, int_layout),
                (Symbol::intern("c"), 9, bool_layout),
            ],
            ..Layout::default()
        };
        let mut leaves = Vec::new();
        assert_eq!(collect_fields(&packed, 0, 0, &mut leaves), Some((24, 8)));
    }
}
