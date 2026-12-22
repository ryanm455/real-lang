use std::collections::{HashMap, HashSet};

use symbols::interner::Symbol;
use syntax::{
    ast::{Expr, ExprKind, Function, ParamMode, Stmt, StmtKind},
    ty::TypeKind,
    type_provider::TypeStorage,
    visit::{AstMut, AstVisit, walk_expr, walk_expr_mut},
};

const MAX_INLINE_NODES: usize = 25;
const MAX_DEPTH: usize = 6;

struct InlineCandidate {
    params: Vec<Symbol>,
    bindings: Vec<(Symbol, Expr)>,
    ret: Expr,
}

pub(crate) fn inline_and_prune(ast: &mut Vec<Stmt>, store: &TypeStorage) {
    let mut candidates = HashMap::new();
    for stmt in ast.iter() {
        if let StmtKind::Fn(func) = &stmt.kind
            && let Some(candidate) = extract_candidate(func)
        {
            candidates.insert(func.prototype.name, candidate);
        }
    }

    let mut inlined = HashSet::new();
    if !candidates.is_empty() {
        let mut inliner = Inliner {
            candidates: &candidates,
            store,
            active: Vec::new(),
            depth: 0,
            inlined: &mut inlined,
        };
        for stmt in ast.iter_mut() {
            if let StmtKind::Fn(func) = &mut stmt.kind {
                inliner.active.push(func.prototype.name);
                for body_stmt in &mut func.body {
                    inliner.visit_stmt(body_stmt);
                }
                inliner.active.pop();
            }
        }
    }

    prune_dead_functions(ast, store, &inlined);
}

fn extract_candidate(func: &Function) -> Option<InlineCandidate> {
    if func.prototype.is_extern || func.prototype.name.as_str() == "main" {
        return None;
    }
    if func
        .prototype
        .params
        .iter()
        .any(|p| p.mode == ParamMode::Mutate)
    {
        return None;
    }
    let (last, prefix) = func.body.split_last()?;
    let StmtKind::Return(Some(ret)) = &last.kind else {
        return None;
    };

    let mut bindings = Vec::with_capacity(prefix.len());
    let mut counter = NodeCounter {
        nodes: 0,
        has_closure: false,
    };
    for stmt in prefix {
        let StmtKind::VarDecl(name, false, _, Some(init)) = &stmt.kind else {
            return None;
        };
        counter.visit_expr(init);
        if counter.has_closure || counter.nodes > MAX_INLINE_NODES {
            return None;
        }
        bindings.push((*name, init.clone()));
    }
    counter.visit_expr(ret);
    if counter.has_closure || counter.nodes > MAX_INLINE_NODES {
        return None;
    }

    Some(InlineCandidate {
        params: func.prototype.params.iter().map(|p| p.name).collect(),
        bindings,
        ret: ret.clone(),
    })
}

struct NodeCounter {
    nodes: usize,
    has_closure: bool,
}

impl AstVisit for NodeCounter {
    fn visit_expr(&mut self, expr: &Expr) {
        self.nodes += 1;
        if matches!(expr.kind, ExprKind::Closure(_)) {
            self.has_closure = true;
            return;
        }
        walk_expr(self, expr);
    }
}

struct Inliner<'a> {
    candidates: &'a HashMap<Symbol, InlineCandidate>,
    store: &'a TypeStorage,
    active: Vec<Symbol>,
    depth: usize,
    inlined: &'a mut HashSet<Symbol>,
}

impl AstMut for Inliner<'_> {
    fn visit_expr(&mut self, expr: &mut Expr) {
        walk_expr_mut(self, expr);

        let ExprKind::Call(call) = &mut expr.kind else {
            return;
        };
        let ExprKind::Variable(callee_name) = call.callee.kind else {
            return;
        };
        match call.callee.ty.get_kind(self.store) {
            TypeKind::Callable(..) => return,
            TypeKind::Function(f) if f.buffer_op.is_some() => return,
            _ => {}
        }
        let Some(candidate) = self.candidates.get(&callee_name) else {
            return;
        };
        if self.active.contains(&callee_name) || self.depth >= MAX_DEPTH {
            return;
        }
        if call.args.len() != candidate.params.len() {
            return;
        }
        if call
            .args
            .iter()
            .any(|arg| matches!(arg.kind, ExprKind::Temporary(..)))
        {
            return;
        }

        let args = std::mem::take(&mut call.args);
        let mut renames = HashMap::with_capacity(candidate.params.len() + candidate.bindings.len());
        let mut bindings = Vec::with_capacity(candidate.params.len() + candidate.bindings.len());
        for (param, arg) in candidate.params.iter().zip(args) {
            let fresh = param.fresh();
            renames.insert(*param, fresh);
            bindings.push((fresh, arg));
        }

        self.inlined.insert(callee_name);
        self.active.push(callee_name);
        self.depth += 1;
        for (name, init) in &candidate.bindings {
            let mut init = init.clone();
            Renamer { map: &mut renames }.visit_expr(&mut init);
            self.visit_expr(&mut init);
            let fresh = name.fresh();
            renames.insert(*name, fresh);
            bindings.push((fresh, init));
        }
        let mut ret = candidate.ret.clone();
        Renamer { map: &mut renames }.visit_expr(&mut ret);
        self.visit_expr(&mut ret);
        self.depth -= 1;
        self.active.pop();

        let ty = expr.ty;
        let span = expr.span;
        *expr = if bindings.is_empty() {
            ret
        } else {
            Expr::new(ExprKind::Bind(bindings, Box::new(ret)), ty, span)
        };
    }
}

struct Renamer<'a> {
    map: &'a mut HashMap<Symbol, Symbol>,
}

impl Renamer<'_> {
    fn restore(&mut self, old: Symbol, prev: Option<Symbol>) {
        match prev {
            Some(p) => {
                self.map.insert(old, p);
            }
            None => {
                self.map.remove(&old);
            }
        }
    }
}

impl AstMut for Renamer<'_> {
    fn visit_expr(&mut self, expr: &mut Expr) {
        match &mut expr.kind {
            ExprKind::Variable(name) => {
                if let Some(&fresh) = self.map.get(name) {
                    *name = fresh;
                }
            }
            ExprKind::Match(m) => {
                self.visit_expr(&mut m.subject);
                for arm in &mut m.arms {
                    let saved = arm.binding.as_mut().map(|binding| {
                        let old = *binding;
                        let fresh = old.fresh();
                        *binding = fresh;
                        (old, self.map.insert(old, fresh))
                    });
                    self.visit_expr(&mut arm.value);
                    for e in &mut arm.cleanup {
                        self.visit_expr(e);
                    }
                    if let Some((old, prev)) = saved {
                        self.restore(old, prev);
                    }
                }
            }
            ExprKind::Temporary(value, name, cleanup) => {
                self.visit_expr(value);
                let old = *name;
                let fresh = old.fresh();
                *name = fresh;
                let prev = self.map.insert(old, fresh);
                for e in cleanup {
                    self.visit_expr(e);
                }
                self.restore(old, prev);
            }
            ExprKind::Bind(bindings, body) => {
                let mut saved = Vec::with_capacity(bindings.len());
                for (name, init) in bindings {
                    self.visit_expr(init);
                    let old = *name;
                    let fresh = old.fresh();
                    *name = fresh;
                    saved.push((old, self.map.insert(old, fresh)));
                }
                self.visit_expr(body);
                for (old, prev) in saved.into_iter().rev() {
                    self.restore(old, prev);
                }
            }
            _ => walk_expr_mut(self, expr),
        }
    }
}

fn prune_dead_functions(ast: &mut Vec<Stmt>, store: &TypeStorage, inlined: &HashSet<Symbol>) {
    let mut fn_map = HashMap::new();
    for (idx, stmt) in ast.iter().enumerate() {
        if let StmtKind::Fn(func) = &stmt.kind {
            fn_map.insert(func.prototype.name, idx);
        }
    }

    let mut reachable = HashSet::new();
    let mut worklist = Vec::new();
    for (idx, stmt) in ast.iter().enumerate() {
        if let StmtKind::Fn(func) = &stmt.kind
            && (func.prototype.is_extern
                || func.prototype.name.as_str() == "main"
                || (!store.is_stdlib_file(func.prototype.ty.span.file_id)
                    && !inlined.contains(&func.prototype.name)))
            && reachable.insert(func.prototype.name)
        {
            worklist.push(idx);
        }
    }

    while let Some(idx) = worklist.pop() {
        let StmtKind::Fn(func) = &ast[idx].kind else {
            continue;
        };
        let mut collector = RefCollector {
            fn_map: &fn_map,
            reachable: &mut reachable,
            worklist: &mut worklist,
        };
        for stmt in &func.body {
            collector.visit_stmt(stmt);
        }
    }

    ast.retain(|stmt| match &stmt.kind {
        StmtKind::Fn(func) => reachable.contains(&func.prototype.name),
        _ => true,
    });
}

struct RefCollector<'a> {
    fn_map: &'a HashMap<Symbol, usize>,
    reachable: &'a mut HashSet<Symbol>,
    worklist: &'a mut Vec<usize>,
}

impl RefCollector<'_> {
    fn mark(&mut self, name: Symbol) {
        if let Some(&idx) = self.fn_map.get(&name)
            && self.reachable.insert(name)
        {
            self.worklist.push(idx);
        }
    }
}

impl AstVisit for RefCollector<'_> {
    fn visit_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Variable(name) | ExprKind::FunctionValue(name) => {
                self.mark(*name);
            }
            ExprKind::ClosureValue {
                function,
                destructor,
                ..
            } => {
                self.mark(*function);
                self.mark(*destructor);
            }
            _ => {}
        }
        walk_expr(self, expr);
    }
}
