use std::collections::{HashMap, HashSet};

use crate::{ControlFlowGraph, IrOperand, Phi};

// SSA Converter
pub struct SsaConverter {
    current_version: HashMap<String, usize>,
}

impl SsaConverter {
    pub fn new() -> Self {
        Self {
            current_version: HashMap::new(),
        }
    }

    pub fn convert(&mut self, cfg: &mut ControlFlowGraph) {
        for block in &mut cfg.blocks {
            for instruction in &mut block.instructions {
                for operand in instruction.operands_mut() {
                    if let IrOperand::Variable(var_name) = operand {
                        let version = self.current_version.entry(var_name.clone()).or_insert(0);
                        *version += 1;
                        // Rename the variable with its SSA version
                        *var_name = format!("{}_{}", var_name, version);
                    }
                }
            }
        }
    }

    pub fn insert_phi_nodes(&mut self, cfg: &mut ControlFlowGraph) {
        let mut phi_nodes_to_insert = Vec::new();

        for (block_index, block) in cfg.blocks.iter().enumerate() {
            if block.predecessors.len() > 1 {
                let mut phi_incoming = vec![];
                for &predecessor in &block.predecessors {
                    for instruction in &cfg.blocks[predecessor].instructions {
                        for operand in instruction.operands() {
                            if let IrOperand::Variable(var_name) = operand {
                                if let Some(version) = self.current_version.get(var_name) {
                                    phi_incoming.push((
                                        IrOperand::Variable(format!("{}_{}", var_name, version)),
                                        predecessor,
                                    ));
                                }
                            }
                        }
                    }
                }
                phi_nodes_to_insert.push((block_index, phi_incoming));
            }
        }

        // Now insert the phi nodes
        for (block_index, phi_incoming) in phi_nodes_to_insert {
            let phi_node = Box::new(Phi {
                result: IrOperand::Variable(format!("phi_{}", block_index)),
                incoming: phi_incoming,
            });
            cfg.blocks[block_index].instructions.insert(0, phi_node);
        }
    }
}

// Common Subexpression Elimination
pub struct CommonSubexpressionElimination;

impl CommonSubexpressionElimination {
    pub fn optimize(&self, cfg: &mut ControlFlowGraph) {
        // let mut expr_map: HashMap<IrExprKind, IrOperand> = HashMap::new();

        // for block in &mut cfg.blocks {
        //     for instruction in &mut block.instructions {
        //         if let Some(bin_op) = instruction.as_any().downcast_mut::<BinaryOp>() {
        //             if let Some(existing_operand) = expr_map.get(&bin_op.kind()) {
        //                 // Replace redundant expression with the existing operand
        //                 bin_op.result = existing_operand.clone();
        //             } else {
        //                 expr_map.insert(bin_op.kind(), bin_op.result.clone());
        //             }
        //         }
        //     }
        // }
    }
}

// Dead Code Elimination
pub struct DeadCodeElimination;

impl DeadCodeElimination {
    pub fn optimize(&self, cfg: &mut ControlFlowGraph) {
        let mut used_vars = HashSet::new();

        // First pass: collect used variables
        for block in &cfg.blocks {
            for instruction in &block.instructions {
                for operand in instruction.operands() {
                    if let IrOperand::Variable(var_name) = operand {
                        used_vars.insert(var_name.clone());
                    }
                }
            }
        }

        // Second pass: remove unused instructions
        for block in &mut cfg.blocks {
            block.instructions.retain(|instruction| {
                instruction.is_side_effect() || used_vars.contains(instruction.result_name())
            });
        }
    }
}
