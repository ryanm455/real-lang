//! Mid-end MIR optimization pipeline.
pub mod bce;
pub mod const_fold;
pub mod devirt;
pub mod gvn;
pub mod inline;
pub mod licm;
pub mod rc;

use crate::mir::Program;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptLevel {
    #[default]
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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Speed => "speed",
            Self::SpeedAndSize => "speed_and_size",
        }
    }

    pub fn is_optimized(self) -> bool {
        !matches!(self, Self::None)
    }
}

impl std::fmt::Display for OptLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Run the mid-end optimization pipeline on `program`.
pub fn optimize(program: &mut Program, level: OptLevel) {
    // Promote `Linkage::Local` globals used only inside `main` into locals before folding/analysis.
    if level.is_optimized() {
        const_fold::promote_main_globals(program);
    }

    // Pass 1: initial constant folding (`needsDrop`, `sizeOf`, constant branches, dead blocks).
    const_fold::run(program);

    // Pass 2: general CFG inlining (inlines arithmetic, Array/String/Range ops, small helpers).
    let mut inlined = inline::run(program, level);
    const_fold::run(program);

    // Pass 3: devirtualize closures/function values and stack-promote non-escaping closures.
    if devirt::run(program) {
        const_fold::run(program);
        // Second inline round to inline newly devirtualized closure/callback bodies (e.g. map/filter).
        inlined.extend(inline::run(program, level));
        const_fold::run(program);
    }

    // Pass 4: reference-counting & bounds-check elimination.
    rc::run(program, level);
    bce::run(program);

    // Pass 5: loop-invariant code motion & global value numbering at optimization levels.
    if level.is_optimized() {
        licm::run(program);
        gvn::run(program);
        const_fold::run(program);
        // Re-run BCE & RC after LICM/GVN/const-fold exposed loop-invariant limits and collapsed branches.
        bce::run(program);
        rc::run(program, level);
    }

    const_fold::run(program);
    inline::prune_dead_functions(program, &inlined);
}
