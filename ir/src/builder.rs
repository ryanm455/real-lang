use std::{collections::HashMap, fmt};

use crate::invalid_ir;
use errors::{FileId, IRError, Located, SimpleSpan};
use symbols::interner::Symbol;

pub type IrBlockRef = Symbol;

pub struct IrBlock<Ir> {
    stmts: Vec<Ir>,
    name: IrBlockRef,
}

impl<Ir: fmt::Display> Default for IrBlock<Ir> {
    fn default() -> Self {
        Self {
            stmts: vec![],
            name: Symbol::intern("block").fresh(),
        }
    }
}

impl<Ir: fmt::Display> fmt::Display for IrBlock<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}:", self.name.as_str())?;
        for stmt in &self.stmts {
            writeln!(f, "\t{stmt}")?;
        }
        Ok(())
    }
}

pub struct IrBuilder<Ir> {
    pos: Option<IrBlockRef>,
    blocks: HashMap<IrBlockRef, IrBlock<Ir>>,
    file_id: FileId,
}

impl<Ir: fmt::Display> fmt::Display for IrBuilder<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut blocks: Vec<_> = self.blocks.values().collect();
        blocks.sort_by_key(|block| block.name.as_usize());
        for (i, block) in blocks.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{block}")?;
        }
        Ok(())
    }
}

impl<Ir: fmt::Display> IrBuilder<Ir> {
    pub fn new(file_id: FileId) -> Self {
        Self {
            pos: None,
            blocks: HashMap::new(),
            file_id,
        }
    }

    pub fn create_block(&mut self) -> IrBlockRef {
        let block = IrBlock::<Ir>::default();
        let name = block.name;
        self.blocks.insert(name, block);
        name
    }

    pub fn switch_to_block(&mut self, block: IrBlockRef) -> Result<(), Located<IRError>> {
        if !self.blocks.contains_key(&block) {
            return Err(invalid_ir(
                SimpleSpan::new(0, 0, self.file_id),
                "Block does not exist!",
            ));
        }
        self.pos = Some(block);
        Ok(())
    }

    pub fn insert_stmt(&mut self, stmt: Ir) -> Result<(), Located<IRError>> {
        let block = self
            .pos
            .and_then(|p| self.blocks.get_mut(&p))
            .ok_or_else(|| {
                invalid_ir(
                    SimpleSpan::new(0, 0, self.file_id),
                    "No current block to insert statement",
                )
            })?;
        block.stmts.push(stmt);
        Ok(())
    }

    pub fn get_num_blocks(&self) -> usize {
        self.blocks.len()
    }
}
