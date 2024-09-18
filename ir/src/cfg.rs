use crate::IrInstruction;

#[derive(Debug)]
pub struct BasicBlock {
    pub instructions: Vec<Box<dyn IrInstruction>>,
    pub predecessors: Vec<usize>,
    pub successors: Vec<usize>,
}

#[derive(Debug)]
pub struct ControlFlowGraph {
    pub(crate) blocks: Vec<BasicBlock>,
    entry: usize,
    exit: usize,
}

impl ControlFlowGraph {
    pub(crate) fn new() -> Self {
        Self {
            blocks: vec![],
            entry: 0,
            exit: 0,
        }
    }

    pub(crate) fn add_block(&mut self) -> usize {
        let index = self.blocks.len();
        self.blocks.push(BasicBlock {
            instructions: vec![],
            predecessors: vec![],
            successors: vec![],
        });
        index
    }

    pub(crate) fn add_edge(&mut self, from: usize, to: usize) {
        self.blocks[from].successors.push(to);
        self.blocks[to].predecessors.push(from);
    }

    pub fn get_block(&self, index: usize) -> &BasicBlock {
        &self.blocks[index]
    }
}
