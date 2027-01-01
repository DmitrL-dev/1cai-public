//! Tree evaluator for the bundled client functions. Each call gets its own locals,
//! but values that name objects refer to the same arena for the entire execution.
use super::debugger::Recording;
use super::syntax::*;
use heap::{Heap, Val};
use serde_json::Value as Json;
use std::collections::BTreeMap;

mod heap;
mod locals;
#[cfg(test)]
mod tests;

const MAX_DEPTH: usize = 40;
const MAX_NODES: usize = 1_000_000;
const MAX_RETURNS: usize = 4096;
const MAX_ITEMS: usize = 128;

fn runtime(line: usize) -> Fault {
    Fault {
        code: "BSL_RUNTIME",
        line,
    }
}

fn limit(line: usize) -> Fault {
    Fault {
        code: "BSL_LIMIT",
        line,
    }
}

pub(super) fn execute(
    functions: &[Function],
    entry: &str,
    input: Json,
    recording: Option<&mut Recording>,
) -> Outcome<(Json, Vec<usize>)> {
    let line = functions.first().map_or(1, |f| f.line);
    let mut vm = Vm {
        functions,
        heap: Heap::new(),
        remaining: MAX_NODES,
        returns: Vec::new(),
        recording,
    };
    let arg = vm.heap.import(&input, line, 0)?;
    let result = vm.call(entry, &[arg], line, 0)?;
    let line = vm.returns.last().copied().unwrap_or(line);
    Ok((vm.heap.export(result, line)?, vm.returns))
}

type Frame<'a> = BTreeMap<&'a str, Val<'a>>;

struct Vm<'a, 'd> {
    functions: &'a [Function],
    heap: Heap<'a>,
    remaining: usize,
    returns: Vec<usize>,
    recording: Option<&'d mut Recording>,
}

impl<'a> Vm<'a, '_> {
    fn before(&mut self, line: usize, frame: &Frame<'a>) -> Outcome<()> {
        if let Some(recording) = &mut self.recording {
            recording.before(line, || locals::snapshot(&self.heap, frame, line))?;
        }
        Ok(())
    }

    fn step(&mut self, line: usize, depth: usize) -> Outcome<()> {
        if depth > MAX_DEPTH || self.remaining == 0 {
            return Err(limit(line));
        }
        self.remaining -= 1;
        Ok(())
    }

    fn call(
        &mut self,
        name: &str,
        args: &[Val<'a>],
        line: usize,
        depth: usize,
    ) -> Outcome<Val<'a>> {
        self.step(line, depth)?;
        let function = self
            .functions
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| runtime(line))?;
        if args.len() != function.params.len() {
            return Err(runtime(line));
        }
        let mut frame = function
            .params
            .iter()
            .map(String::as_str)
            .zip(args.iter().copied())
            .collect();
        if let Some(recording) = &mut self.recording {
            recording.enter(&function.name, line)?;
        }
        let result = self.block(&function.body, &mut frame, depth + 1)?;
        if let Some(recording) = &mut self.recording {
            recording.leave();
        }
        result.ok_or_else(|| runtime(function.line))
    }

    fn block(
        &mut self,
        body: &'a [Statement],
        frame: &mut Frame<'a>,
        depth: usize,
    ) -> Outcome<Option<Val<'a>>> {
        for stmt in body {
            let line = stmt.line;
            self.step(line, depth)?;
            self.before(line, frame)?;
            let next = depth + 1;
            match &stmt.kind {
                Kind::Assign(name, expr) => {
                    let value = self.eval(expr, frame, line, next)?;
                    frame.insert(name, value);
                }
                Kind::SetField(name, field, expr) => {
                    let object = *frame.get(name.as_str()).ok_or_else(|| runtime(line))?;
                    let value = self.eval(expr, frame, line, next)?;
                    self.heap.set_field(object, field, value, line)?;
                }
                Kind::Invoke(Expr::Method(base, method, args)) => {
                    let object = self.eval(base, frame, line, next)?;
                    let args = self.arguments(args, frame, line, next)?;
                    self.heap.mutate(object, method, &args, line)?;
                }
                Kind::Invoke(call @ Expr::Call(..)) => {
                    self.eval(call, frame, line, next)?;
                }
                Kind::Invoke(_) => return Err(runtime(line)),
                Kind::If(branches, otherwise) => {
                    let mut selected = otherwise;
                    for (index, branch) in branches.iter().enumerate() {
                        // The first condition is the statement itself. Further
                        // conditions run only when prior branches did not match.
                        if index > 0 {
                            self.before(branch.line, frame)?;
                        }
                        if self
                            .eval(&branch.condition, frame, branch.line, next)?
                            .boolean(branch.line)?
                        {
                            selected = &branch.body;
                            break;
                        }
                    }
                    if let Some(value) = self.block(selected, frame, next)? {
                        return Ok(Some(value));
                    }
                }
                Kind::Each(name, source, body) => {
                    let collection = self.eval(source, frame, line, next)?;
                    for i in 0..self.heap.len(collection, line)? {
                        // Empty loop bodies must also consume execution budget.
                        self.step(line, next)?;
                        let item = self.heap.item(collection, i, line)?;
                        frame.insert(name, item);
                        if let Some(value) = self.block(body, frame, next)? {
                            return Ok(Some(value));
                        }
                    }
                }
                Kind::Return(expr) => {
                    let value = self.eval(expr, frame, line, next)?;
                    if self.returns.len() == MAX_RETURNS {
                        return Err(limit(line));
                    }
                    self.returns.push(line);
                    return Ok(Some(value));
                }
            }
            if frame.len() > MAX_ITEMS {
                return Err(limit(line));
            }
        }
        Ok(None)
    }

    fn arguments(
        &mut self,
        args: &'a [Expr],
        frame: &Frame<'a>,
        line: usize,
        depth: usize,
    ) -> Outcome<Vec<Val<'a>>> {
        if args.len() > MAX_ITEMS {
            return Err(limit(line));
        }
        args.iter()
            .map(|expr| self.eval(expr, frame, line, depth))
            .collect()
    }

    fn eval(
        &mut self,
        expr: &'a Expr,
        frame: &Frame<'a>,
        line: usize,
        depth: usize,
    ) -> Outcome<Val<'a>> {
        self.step(line, depth)?;
        let next = depth + 1;
        match expr {
            Expr::Undefined => Ok(Val::Undefined),
            Expr::Bool(b) => Ok(Val::Bool(*b)),
            Expr::Number(n) => Ok(Val::Number(*n)),
            Expr::Text(s) => Val::text(s, line),
            Expr::Var(name) => frame
                .get(name.as_str())
                .copied()
                .ok_or_else(|| runtime(line)),
            Expr::Field(base, field) => {
                let base = self.eval(base, frame, line, next)?;
                self.heap.field(base, field, line)
            }
            Expr::Index(base, key) => {
                let base = self.eval(base, frame, line, next)?;
                let key = self.eval(key, frame, line, next)?;
                self.heap.lookup(base, key, line)
            }
            Expr::New(kind, args) => {
                let args = self.arguments(args, frame, line, next)?;
                self.heap.construct(kind, &args, line)
            }
            Expr::Call(name, args) => {
                let args = self.arguments(args, frame, line, next)?;
                self.call(name, &args, line, next)
            }
            Expr::Method(base, name, args) => {
                let base = self.eval(base, frame, line, next)?;
                let args = self.arguments(args, frame, line, next)?;
                match (name.as_str(), args.as_slice()) {
                    ("получить", [key]) => self.heap.lookup(base, *key, line),
                    _ => Err(runtime(line)),
                }
            }
            Expr::Choose(condition, yes, no) => {
                let selected = if self.eval(condition, frame, line, next)?.boolean(line)? {
                    yes
                } else {
                    no
                };
                self.eval(selected, frame, line, next)
            }
            Expr::Unary(op, arg) => {
                let value = self.eval(arg, frame, line, next)?;
                match (op, value) {
                    (Unary::Not, Val::Bool(b)) => Ok(Val::Bool(!b)),
                    (Unary::Neg, Val::Number(n)) => n
                        .checked_neg()
                        .map(Val::Number)
                        .ok_or_else(|| runtime(line)),
                    _ => Err(runtime(line)),
                }
            }
            Expr::Binary(op, left, right) => {
                let lhs = self.eval(left, frame, line, next)?;
                if matches!(op, Binary::And) && !lhs.boolean(line)? {
                    return Ok(Val::Bool(false));
                }
                let rhs = self.eval(right, frame, line, next)?;
                match (op, lhs, rhs) {
                    (Binary::And, _, Val::Bool(b)) => Ok(Val::Bool(b)),
                    (Binary::Equal, a, b) => Ok(Val::Bool(a == b)),
                    (Binary::NotEqual, a, b) => Ok(Val::Bool(a != b)),
                    (Binary::Greater, Val::Number(a), Val::Number(b)) => Ok(Val::Bool(a > b)),
                    (Binary::GreaterEqual, Val::Number(a), Val::Number(b)) => Ok(Val::Bool(a >= b)),
                    (Binary::Add, Val::Number(a), Val::Number(b)) => a
                        .checked_add(b)
                        .map(Val::Number)
                        .ok_or_else(|| runtime(line)),
                    _ => Err(runtime(line)),
                }
            }
        }
    }
}
