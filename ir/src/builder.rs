use std::{collections::HashMap, fmt};

use errors::{FileId, IRError, Located, SimpleSpan};
use symbols::interner::Symbol;

pub type IrBlockRef = Symbol;

pub struct IrBlock<Ir> {
    stmts: Vec<Ir>,
    name: IrBlockRef,
    sealed: bool,
}

impl<Ir: fmt::Display> Default for IrBlock<Ir> {
    fn default() -> Self {
        Self {
            stmts: vec![],
            name: Symbol::intern("block").fresh(),
            sealed: false,
        }
    }
}

impl<Ir: fmt::Display> fmt::Display for IrBlock<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}:", self.name.as_str())?;
        for stmt in &self.stmts {
            writeln!(f, "\t{}", stmt)?;
        }
        Ok(())
    }
}

impl<Ir: fmt::Display> IrBlock<Ir> {
    pub fn new() -> Self {
        IrBlock::default()
    }

    pub fn seal_block(&mut self) {
        self.sealed = true;
    }

    pub fn is_block_sealed(self) -> bool {
        self.sealed
    }

    pub fn insert_stmt(&mut self, stmt: Ir) {
        self.stmts.push(stmt);
    }

    pub fn get_ref(&self) -> IrBlockRef {
        self.name
    }
}

pub struct IrBuilder<Ir> {
    pos: Option<IrBlockRef>,
    blocks: HashMap<IrBlockRef, IrBlock<Ir>>,
    file_id: FileId,
}

impl<Ir: fmt::Display> fmt::Display for IrBuilder<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let blocks = self
            .blocks
            .values()
            .map(|f| format!("{}", f))
            .collect::<Vec<_>>()
            .join("\n");
        write!(f, "{}", blocks)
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

    fn get_block(&self, block: IrBlockRef) -> Result<&IrBlock<Ir>, Located<IRError>> {
        if let Some(block) = self.blocks.get(&block) {
            Ok(block)
        } else {
            Err(Located::new(
                IRError::InvalidIR {
                    message: "Block does not exist!".to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            ))
        }
    }

    fn get_block_mut(&mut self, block: IrBlockRef) -> Result<&mut IrBlock<Ir>, Located<IRError>> {
        if let Some(block) = self.blocks.get_mut(&block) {
            Ok(block)
        } else {
            Err(Located::new(
                IRError::InvalidIR {
                    message: "Block does not exist!".to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            ))
        }
    }

    pub fn current_block(&self) -> Option<IrBlockRef> {
        self.pos
    }

    pub fn create_block(&mut self) -> IrBlockRef {
        let block = IrBlock::<Ir>::new();

        let block_name = block.name;

        self.blocks.insert(block.name, block);

        block_name
    }

    pub fn switch_to_block(&mut self, block: IrBlockRef) -> Result<(), Located<IRError>> {
        let block = self.get_block_mut(block)?;
        self.pos = Some(block.name);
        Ok(())
    }

    pub fn seal_block(&mut self, block: IrBlockRef) -> Result<(), Located<IRError>> {
        let block = self.get_block_mut(block)?;
        block.seal_block();
        Ok(())
    }

    pub fn insert_stmt(&mut self, stmt: Ir) -> Result<(), Located<IRError>> {
        let block = self
            .pos
            .and_then(|p| self.blocks.get_mut(&p))
            .ok_or_else(|| {
                Located::new(
                    IRError::InvalidIR {
                        message: "No current block to insert statement".to_string(),
                    },
                    SimpleSpan::new(0, 0, self.file_id),
                )
            })?;

        block.insert_stmt(stmt);
        Ok(())
    }

    pub fn get_num_blocks(&self) -> usize {
        self.blocks.len()
    }

    fn export(mut self) -> Vec<IrBlock<Ir>> {
        self.blocks.drain().map(|b| b.1).collect()
    }
}
