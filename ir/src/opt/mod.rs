//! Mid-end MIR optimization pipeline.
pub mod bce;
pub mod const_fold;
pub mod devirt;
pub mod inline;
pub mod rc;

use crate::mir::Program;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    None,
    Speed,
    SpeedAndSize,
}

impl OptLevel {
    pub fn parse(level: &str) -> Self {
        match level {
            "speed" => Self::Speed,
            "speed_and_size" => Self::SpeedAndSize,
            _ => Self::None,
        }
    }

    pub fn is_optimized(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Run the mid-end optimization pipeline on `program`.
pub fn optimize(program: &mut Program, level: OptLevel) {
    // Pass 1: initial constant folding (`needsDrop`, `sizeOf`, constant branches, dead blocks).
    const_fold::run(program);

    // Pass 2: general CFG inlining (inlines arithmetic, Array/String/Range ops, small helpers).
    let inlined_first = inline::run(program, level);
    const_fold::run(program);

    // Pass 3: devirtualize closures/function values and stack-promote non-escaping closures.
    let devirt_changed = devirt::run(program);
    if devirt_changed {
        const_fold::run(program);
        // Second inline round to inline newly devirtualized closure/callback bodies (e.g. map/filter).
        let inlined_second = inline::run(program, level);
        let mut all_inlined = inlined_first;
        all_inlined.extend(inlined_second);
        const_fold::run(program);
        rc::run(program);
        bce::run(program);
        const_fold::run(program);
        inline::prune_dead_functions(program, &all_inlined);
    } else {
        rc::run(program);
        bce::run(program);
        const_fold::run(program);
        inline::prune_dead_functions(program, &inlined_first);
    }
}
