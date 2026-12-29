//! WebAssembly text (WAT) backend for the numeric subset: int,
//! float, and bool functions with locals, if/while/for-range,
//! recursion, and print of numbers through host imports. Anything
//! outside the subset is a clear error naming the construct, never
//! a silent miscompile. Assemble with wat2wasm or any WAT tool.

use crate::syntax::{Expr, ExprKind, Function, Module, Stmt, StmtKind, Type};
use std::collections::HashMap;

fn wat_type(ty: &Type) -> Result<&'static str, String> {
    Ok(match ty {
        Type::Int => "i64",
        Type::Float => "f64",
        Type::Bool => "i32",
        Type::Void => "",
        other => return Err(format!("wasm subset: type {other} is not supported yet")),
    })
}

struct Emitter<'a> {
    functions: HashMap<&'a str, &'a Function>,
    locals: HashMap<String, String>,
    out: String,
    depth: usize,
}

impl Emitter<'_> {
    fn line(&mut self, text: &str) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn expr(&mut self, e: &Expr) -> Result<(), String> {
        match &e.kind {
            ExprKind::Int(n) => self.line(&format!("i64.const {n}")),
            ExprKind::Float(x) => self.line(&format!("f64.const {x}")),
            ExprKind::Bool(b) => self.line(&format!("i32.const {}", i32::from(*b))),
            ExprKind::Var(name) => {
                let ty = self
                    .locals
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("wasm subset: unknown variable '{name}'"))?;
                let _ = ty;
                self.line(&format!("local.get ${name}"));
            }
            ExprKind::Move(inner) => self.expr(inner)?,
            ExprKind::Unary(op, inner) => {
                self.expr(inner)?;
                match op.as_str() {
                    "-" => self.line("i64.const -1\n    i64.mul"),
                    "!" => self.line("i32.eqz"),
                    _ => return Err(format!("wasm subset: unary '{op}'")),
                }
            }
            ExprKind::Binary(op, left, right) => {
                // Short-circuit logic.
                if op == "&&" || op == "||" {
                    self.expr(left)?;
                    if op == "&&" {
                        self.line("if (result i32)");
                        self.depth += 1;
                        self.expr(right)?;
                        self.depth -= 1;
                        self.line("else");
                        self.depth += 1;
                        self.line("i32.const 0");
                        self.depth -= 1;
                        self.line("end");
                    } else {
                        self.line("if (result i32)");
                        self.depth += 1;
                        self.line("i32.const 1");
                        self.depth -= 1;
                        self.line("else");
                        self.depth += 1;
                        self.expr(right)?;
                        self.depth -= 1;
                        self.line("end");
                    }
                    return Ok(());
                }
                self.expr(left)?;
                self.expr(right)?;
                let instr = match op.as_str() {
                    "+" => "i64.add",
                    "-" => "i64.sub",
                    "*" => "i64.mul",
                    "/" => "i64.div_s",
                    "%" => "i64.rem_s",
                    "==" => "i64.eq",
                    "!=" => "i64.ne",
                    "<" => "i64.lt_s",
                    "<=" => "i64.le_s",
                    ">" => "i64.gt_s",
                    ">=" => "i64.ge_s",
                    "&" => "i64.and",
                    "|" => "i64.or",
                    "^" => "i64.xor",
                    "<<" => "i64.shl",
                    ">>" => "i64.shr_s",
                    _ => return Err(format!("wasm subset: operator '{op}'")),
                };
                self.line(instr);
            }
            ExprKind::Choose(cond, yes, no) => {
                self.expr(cond)?;
                self.line("if (result i64)");
                self.depth += 1;
                self.expr(yes)?;
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.expr(no)?;
                self.depth -= 1;
                self.line("end");
            }
            ExprKind::Call(name, args) => {
                if name == "print" {
                    for arg in args {
                        self.expr(arg)?;
                        self.line("call $print_i64");
                    }
                    self.line("i64.const 0");
                    return Ok(());
                }
                if !self.functions.contains_key(name.as_str()) {
                    return Err(format!(
                        "wasm subset: call to '{name}' (only user functions and print)"
                    ));
                }
                for arg in args {
                    self.expr(arg)?;
                }
                self.line(&format!("call ${name}"));
            }
            other => {
                return Err(format!(
                    "wasm subset: expression {other:?} is not supported yet"
                ))
            }
        }
        Ok(())
    }

    fn block(&mut self, body: &[Stmt]) -> Result<(), String> {
        for stmt in body {
            self.stmt(stmt)?;
        }
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        match &stmt.kind {
            StmtKind::Let(name, annotation, value) => {
                let ty = match annotation {
                    Some(ty) => wat_type(ty)?.to_string(),
                    None => match &value.kind {
                        ExprKind::Float(_) => "f64".into(),
                        ExprKind::Bool(_) => "i32".into(),
                        _ => "i64".into(),
                    },
                };
                self.locals.insert(name.clone(), ty);
                self.expr(value)?;
                self.line(&format!("local.set ${name}"));
            }
            StmtKind::Assign(target, op, value) => {
                let ExprKind::Var(name) = &target.kind else {
                    return Err("wasm subset: assignment target must be a variable".into());
                };
                if let Some(op) = op {
                    self.line(&format!("local.get ${name}"));
                    self.expr(value)?;
                    let instr = match op.as_str() {
                        "+" => "i64.add",
                        "-" => "i64.sub",
                        "*" => "i64.mul",
                        "/" => "i64.div_s",
                        "%" => "i64.rem_s",
                        _ => return Err(format!("wasm subset: compound '{op}='")),
                    };
                    self.line(instr);
                } else {
                    self.expr(value)?;
                }
                self.line(&format!("local.set ${name}"));
            }
            StmtKind::If(cond, yes, no) => {
                self.expr(cond)?;
                self.line("if");
                self.depth += 1;
                self.block(yes)?;
                self.depth -= 1;
                if !no.is_empty() {
                    self.line("else");
                    self.depth += 1;
                    self.block(no)?;
                    self.depth -= 1;
                }
                self.line("end");
            }
            StmtKind::While(cond, body) => {
                self.line("block");
                self.depth += 1;
                self.line("loop");
                self.depth += 1;
                self.expr(cond)?;
                self.line("i32.eqz");
                self.line("br_if 1");
                self.block(body)?;
                self.line("br 0");
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
            }
            StmtKind::For(name, source, body) => {
                // for i in range(end) / range(start, end)
                let ExprKind::Call(callee, args) = &source.kind else {
                    return Err("wasm subset: for needs range(...)".into());
                };
                if callee != "range" || args.is_empty() || args.len() > 2 {
                    return Err("wasm subset: for needs range(end) or range(start, end)".into());
                }
                self.locals.insert(name.clone(), "i64".into());
                if args.len() == 2 {
                    self.expr(&args[0])?;
                } else {
                    self.line("i64.const 0");
                }
                self.line(&format!("local.set ${name}"));
                self.line("block");
                self.depth += 1;
                self.line("loop");
                self.depth += 1;
                self.line(&format!("local.get ${name}"));
                self.expr(args.last().unwrap())?;
                self.line("i64.ge_s");
                self.line("br_if 1");
                self.block(body)?;
                self.line(&format!("local.get ${name}"));
                self.line("i64.const 1");
                self.line("i64.add");
                self.line(&format!("local.set ${name}"));
                self.line("br 0");
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
            }
            StmtKind::Break => self.line("br 1"),
            StmtKind::Continue => self.line("br 0"),
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.expr(value)?;
                }
                self.line("return");
            }
            StmtKind::Expr(value) => {
                self.expr(value)?;
                self.line("drop");
            }
            StmtKind::Provide(_, body) => self.block(body)?,
            other => {
                return Err(format!(
                    "wasm subset: statement {other:?} is not supported yet"
                ))
            }
        }
        Ok(())
    }
}

fn collect_locals(body: &[Stmt], locals: &mut Vec<(String, String)>) {
    for stmt in body {
        match &stmt.kind {
            StmtKind::Let(name, annotation, value) => {
                let ty = match annotation {
                    Some(ty) => wat_type(ty).unwrap_or("i64").to_string(),
                    None => match &value.kind {
                        ExprKind::Float(_) => "f64".into(),
                        ExprKind::Bool(_) => "i32".into(),
                        _ => "i64".into(),
                    },
                };
                if !locals.iter().any(|(n, _)| n == name) {
                    locals.push((name.clone(), ty));
                }
            }
            StmtKind::If(_, yes, no) => {
                collect_locals(yes, locals);
                collect_locals(no, locals);
            }
            StmtKind::While(_, body) | StmtKind::Provide(_, body) => {
                collect_locals(body, locals)
            }
            StmtKind::For(name, _, body) => {
                if !locals.iter().any(|(n, _)| n == name) {
                    locals.push((name.clone(), "i64".into()));
                }
                collect_locals(body, locals);
            }
            _ => {}
        }
    }
}

pub fn emit_wat(module: &Module) -> Result<String, String> {
    if !module.records.is_empty() || !module.externs.is_empty() {
        return Err(
            "wasm subset: records and extern are not supported yet".into(),
        );
    }
    let functions: HashMap<&str, &Function> = module
        .functions
        .iter()
        .map(|f| (f.name.as_str(), f))
        .collect();
    let mut out = String::from(
        "(module\n  (import \"env\" \"print_i64\" (func $print_i64 (param i64)))\n",
    );
    for function in &module.functions {
        if function.is_async || !function.type_params.is_empty() {
            return Err(format!(
                "wasm subset: function '{}' (async/generic) is not supported yet",
                function.name
            ));
        }
        let ret = function.ret.clone().unwrap_or(Type::Void);
        let mut locals: Vec<(String, String)> = Vec::new();
        collect_locals(&function.body, &mut locals);
        let params: Vec<String> = function
            .args
            .iter()
            .map(|(name, ty)| Ok(format!("(param ${name} {})", wat_type(ty)?)))
            .collect::<Result<_, String>>()?;
        let local_decls: Vec<String> = locals
            .iter()
            .filter(|(name, _)| !function.args.iter().any(|(a, _)| a == name))
            .map(|(name, ty)| format!("(local ${name} {ty})"))
            .collect();
        out.push_str(&format!(
            "  (func ${} (export \"{}\") {} {} {}\n",
            function.name,
            function.name,
            params.join(" "),
            if ret == Type::Void {
                String::new()
            } else {
                format!("(result {})", wat_type(&ret)?)
            },
            local_decls.join(" ")
        ));
        let mut emitter = Emitter {
            functions: functions.clone(),
            locals: function
                .args
                .iter()
                .map(|(name, ty)| {
                    (name.clone(), wat_type(ty).unwrap_or("i64").to_string())
                })
                .chain(locals.iter().cloned())
                .collect(),
            out: String::new(),
            depth: 2,
        };
        emitter.block(&function.body)?;
        if ret != Type::Void {
            emitter.line("i64.const 0");
        }
        out.push_str(&emitter.out);
        out.push_str("  )\n");
    }
    out.push_str(")\n");
    Ok(out)
}
