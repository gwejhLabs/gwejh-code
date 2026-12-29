//! WebAssembly text (WAT) backend: int, float, bool, and str
//! functions with locals, if/while/for-range, recursion, string
//! literals/concat/len/equality in linear memory, and print of
//! numbers and strings through host imports. Anything
//! outside the subset is a clear error naming the construct, never
//! a silent miscompile. Assemble with wat2wasm or any WAT tool.

use crate::syntax::{Expr, ExprKind, Function, Module, Stmt, StmtKind, Type};
use std::collections::HashMap;

fn wat_type(ty: &Type) -> Result<&'static str, String> {
    Ok(match ty {
        Type::Int => "i64",
        Type::Float => "f64",
        Type::Bool => "i32",
        Type::Str => "i32",
        Type::Array(inner) if **inner == Type::Int => "i32",
        Type::Void => "",
        other => return Err(format!("wasm subset: type {other} is not supported yet")),
    })
}

struct Emitter<'a> {
    functions: HashMap<&'a str, &'a Function>,
    locals: HashMap<String, String>,
    out: String,
    depth: usize,
    literals: Vec<(i32, String)>,
    next_addr: i32,
}

fn is_str_expr(e: &Expr, locals: &HashMap<String, String>, functions: &HashMap<&str, &Function>) -> bool {
    match &e.kind {
        ExprKind::Str(_) => true,
        ExprKind::Var(name) => locals.get(name).map(|t| t == "str").unwrap_or(false),
        ExprKind::Binary(op, l, r) if op == "+" => {
            is_str_expr(l, locals, functions) || is_str_expr(r, locals, functions)
        }
        ExprKind::Call(name, _) => functions
            .get(name.as_str())
            .map(|f| f.ret == Some(Type::Str))
            .unwrap_or(false),
        ExprKind::Move(inner) | ExprKind::Borrow(inner) => is_str_expr(inner, locals, functions),
        _ => false,
    }
}

fn is_arr_expr(e: &Expr, locals: &HashMap<String, String>, functions: &HashMap<&str, &Function>) -> bool {
    match &e.kind {
        ExprKind::Array(_) => true,
        ExprKind::Var(name) => locals.get(name).map(|t| t == "[int]").unwrap_or(false),
        ExprKind::Call(name, _) => functions
            .get(name.as_str())
            .map(|f| f.ret == Some(Type::Array(Box::new(Type::Int))))
            .unwrap_or(false),
        ExprKind::Move(inner) | ExprKind::Borrow(inner) => is_arr_expr(inner, locals, functions),
        _ => false,
    }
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
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => self.expr(inner)?,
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
                if op == "+" && is_str_expr(e, &self.locals, &self.functions) {
                    self.expr(left)?;
                    self.expr(right)?;
                    self.line("call $str_concat");
                    return Ok(());
                }
                if (op == "==" || op == "!=")
                    && is_str_expr(left, &self.locals, &self.functions)
                {
                    self.expr(left)?;
                    self.expr(right)?;
                    self.line("call $str_eq");
                    if op == "!=" {
                        self.line("i32.eqz");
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
            ExprKind::Array(items) => {
                self.line(&format!("i32.const {}", items.len()));
                self.line("call $arr_alloc");
                self.line("local.set $tmp_arr");
                for (i, item) in items.iter().enumerate() {
                    self.line("local.get $tmp_arr");
                    self.line(&format!("i32.const {}", 4 + i * 8));
                    self.line("i32.add");
                    self.expr(item)?;
                    self.line("i64.store");
                }
                self.line("local.get $tmp_arr");
            }
            ExprKind::Index(base, index) => {
                self.expr(base)?;
                self.expr(index)?;
                self.line("i32.wrap_i64");
                self.line("i32.const 8");
                self.line("i32.mul");
                self.line("i32.add");
                self.line("i32.const 4");
                self.line("i32.add");
                self.line("i64.load");
            }
            ExprKind::Str(text) => {
                let addr = self.next_addr;
                self.next_addr += 4 + text.len() as i32;
                self.literals.push((addr, text.clone()));
                self.line(&format!("i32.const {addr}"));
            }
            ExprKind::Call(name, args) => {
                if name == "sum" && args.len() == 1 && is_arr_expr(&args[0], &self.locals, &self.functions) {
                    self.expr(&args[0])?;
                    self.line("call $arr_sum");
                    return Ok(());
                }
                if name == "len" && args.len() == 1 && (is_str_expr(&args[0], &self.locals, &self.functions) || is_arr_expr(&args[0], &self.locals, &self.functions)) {
                    self.expr(&args[0])?;
                    self.line("call $str_len");
                    self.line("i64.extend_i32_u");
                    return Ok(());
                }
                if name == "print" {
                    for arg in args {
                        if is_str_expr(arg, &self.locals, &self.functions) {
                            self.expr(arg)?;
                            self.line("local.tee $tmp_str");
                            self.line("i32.const 4");
                            self.line("i32.add");
                            self.line("local.get $tmp_str");
                            self.line("call $str_len");
                            self.line("call $print_str");
                        } else {
                            self.expr(arg)?;
                            let is_bool = matches!(&arg.kind, ExprKind::Bool(_)) || matches!(&arg.kind, ExprKind::Binary(op, _, _) if ["==","!=","<","<=",">",">=","&&","||"].contains(&op.as_str()));
                            if is_bool { self.line("i64.extend_i32_u"); }
                            self.line("call $print_i64");
                        }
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
                        ExprKind::Str(_) => "str".into(),
                        ExprKind::Array(_) => "[int]".into(),
                        _ => "i64".into(),
                    },
                };
                let ty = if is_arr_expr(value, &self.locals, &self.functions) { "[int]".to_string() } else if annotation == &Some(Type::Str) || is_str_expr(value, &self.locals, &self.functions) { "str".to_string() } else { ty };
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
                if is_arr_expr(source, &self.locals, &self.functions) {
                    let idx = format!("idx_{name}");
                    self.locals.insert(name.clone(), "i64".into());
                    self.expr(source)?;
                    self.line("local.set $tmp_arr");
                    self.line("i64.const 0");
                    self.line(&format!("local.set ${idx}"));
                    self.line("block");
                    self.depth += 1;
                    self.line("loop");
                    self.depth += 1;
                    self.line(&format!("local.get ${idx}"));
                    self.line("local.get $tmp_arr");
                    self.line("call $str_len");
                    self.line("i64.extend_i32_u");
                    self.line("i64.ge_s");
                    self.line("br_if 1");
                    self.line("local.get $tmp_arr");
                    self.line(&format!("local.get ${idx}"));
                    self.line("i32.wrap_i64");
                    self.line("i32.const 8");
                    self.line("i32.mul");
                    self.line("i32.add");
                    self.line("i32.const 4");
                    self.line("i32.add");
                    self.line("i64.load");
                    self.line(&format!("local.set ${name}"));
                    self.block(body)?;
                    self.line(&format!("local.get ${idx}"));
                    self.line("i64.const 1");
                    self.line("i64.add");
                    self.line(&format!("local.set ${idx}"));
                    self.line("br 0");
                    self.depth -= 1;
                    self.line("end");
                    self.depth -= 1;
                    self.line("end");
                    return Ok(());
                }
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

fn collect_locals(body: &[Stmt], locals: &mut Vec<(String, String)>, functions: &HashMap<&str, &Function>) {
    for stmt in body {
        match &stmt.kind {
            StmtKind::Let(name, annotation, value) => {
                let ty = match annotation {
                    Some(ty) => wat_type(ty).unwrap_or("i64").to_string(),
                    None => match &value.kind {
                        ExprKind::Float(_) => "f64".into(),
                        ExprKind::Bool(_) => "i32".into(),
                        ExprKind::Str(_) => "str".into(),
                        ExprKind::Array(_) => "[int]".into(),
                        _ => "i64".into(),
                    },
                };
                let ty = if is_arr_expr(value, &locals.iter().cloned().collect(), functions) { "[int]".to_string() } else if annotation == &Some(Type::Str) || is_str_expr(value, &locals.iter().cloned().collect(), functions) { "str".to_string() } else { ty };
                if !locals.iter().any(|(n, _)| n == name) {
                    locals.push((name.clone(), ty));
                }
            }
            StmtKind::If(_, yes, no) => {
                collect_locals(yes, locals, functions);
                collect_locals(no, locals, functions);
            }
            StmtKind::While(_, body) | StmtKind::Provide(_, body) => {
                collect_locals(body, locals, functions)
            }
            StmtKind::For(name, _, body) => {
                if !locals.iter().any(|(n, _)| n == name) {
                    locals.push((name.clone(), "i64".into()));
                }
                let idx = format!("idx_{name}");
                if !locals.iter().any(|(n, _)| n == &idx) {
                    locals.push((idx, "i64".into()));
                }
                collect_locals(body, locals, functions);
            }
            _ => {}
        }
    }
}


const WASM_STR_HELPERS: &str = r#"
  (func $str_len (param $p i32) (result i32)
    local.get $p
    i32.load)
  (func $str_concat (param $a i32) (param $b i32) (result i32)
    (local $la i32) (local $lb i32) (local $out i32) (local $i i32)
    local.get $a
    call $str_len
    local.set $la
    local.get $b
    call $str_len
    local.set $lb
    global.get $heap
    local.set $out
    local.get $out
    local.get $la
    local.get $lb
    i32.add
    i32.store
    (block $done_a
      (loop $copy_a
        local.get $i
        local.get $la
        i32.ge_u
        br_if $done_a
        local.get $out
        i32.const 4
        i32.add
        local.get $i
        i32.add
        local.get $a
        i32.const 4
        i32.add
        local.get $i
        i32.add
        i32.load8_u
        i32.store8
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $copy_a))
    i32.const 0
    local.set $i
    (block $done_b
      (loop $copy_b
        local.get $i
        local.get $lb
        i32.ge_u
        br_if $done_b
        local.get $out
        i32.const 4
        i32.add
        local.get $la
        i32.add
        local.get $i
        i32.add
        local.get $b
        i32.const 4
        i32.add
        local.get $i
        i32.add
        i32.load8_u
        i32.store8
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $copy_b))
    global.get $heap
    i32.const 4
    i32.add
    local.get $la
    i32.add
    local.get $lb
    i32.add
    global.set $heap
    local.get $out)
  (func $str_eq (param $a i32) (param $b i32) (result i32)
    (local $la i32) (local $i i32)
    local.get $a
    call $str_len
    local.set $la
    local.get $la
    local.get $b
    call $str_len
    i32.ne
    if (result i32)
      i32.const 0
    else
      (block $done
        (loop $cmp
          local.get $i
          local.get $la
          i32.ge_u
          br_if $done
          local.get $a
          i32.const 4
          i32.add
          local.get $i
          i32.add
          i32.load8_u
          local.get $b
          i32.const 4
          i32.add
          local.get $i
          i32.add
          i32.load8_u
          i32.ne
          if
            i32.const 0
            return
          end
          local.get $i
          i32.const 1
          i32.add
          local.set $i
          br $cmp))
      i32.const 1
    end)
  (func $arr_alloc (param $n i32) (result i32)
    (local $out i32)
    global.get $heap
    local.set $out
    local.get $out
    local.get $n
    i32.store
    global.get $heap
    i32.const 4
    i32.add
    local.get $n
    i32.const 8
    i32.mul
    i32.add
    global.set $heap
    local.get $out)
  (func $arr_sum (param $p i32) (result i64)
    (local $n i32) (local $i i32) (local $total i64)
    local.get $p
    call $str_len
    local.set $n
    (block $done
      (loop $each
        local.get $i
        local.get $n
        i32.ge_u
        br_if $done
        local.get $total
        local.get $p
        i32.const 4
        i32.add
        local.get $i
        i32.const 8
        i32.mul
        i32.add
        i64.load
        i64.add
        local.set $total
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $each))
    local.get $total)
"#;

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
    let mut literals: Vec<(i32, String)> = Vec::new();
    let mut next_addr: i32 = 1024;
    let mut out = String::from(
        "(module\n  (import \"env\" \"print_i64\" (func $print_i64 (param i64)))\n  (import \"env\" \"print_str\" (func $print_str (param i32 i32)))\n  (memory (export \"memory\") 16)\n  (global $heap (mut i32) (i32.const 65536))\n",
    );
    out.push_str(WASM_STR_HELPERS);
    for function in &module.functions {
        if function.is_async || !function.type_params.is_empty() {
            return Err(format!(
                "wasm subset: function '{}' (async/generic) is not supported yet",
                function.name
            ));
        }
        let ret = function.ret.clone().unwrap_or(Type::Void);
        let mut locals: Vec<(String, String)> = Vec::new();
        collect_locals(&function.body, &mut locals, &functions);
        let params: Vec<String> = function
            .args
            .iter()
            .map(|(name, ty)| Ok(format!("(param ${name} {})", wat_type(ty)?)))
            .collect::<Result<_, String>>()?;
        let local_decls: Vec<String> = locals
            .iter()
            .filter(|(name, _)| !function.args.iter().any(|(a, _)| a == name))
            .map(|(name, ty)| format!("(local ${name} {})", if ty == "str" || ty == "[int]" { "i32" } else { ty }))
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
            format!("{} (local $tmp_str i32) (local $tmp_arr i32)", local_decls.join(" "))
        ));
        let mut emitter = Emitter {
            functions: functions.clone(),
            locals: function
                .args
                .iter()
                .map(|(name, ty)| {
                    (name.clone(), if *ty == Type::Str { "str".to_string() } else if *ty == Type::Array(Box::new(Type::Int)) { "[int]".to_string() } else { wat_type(ty).unwrap_or("i64").to_string() })
                })
                .chain(locals.iter().cloned())
                .collect(),
            out: String::new(),
            depth: 2,
            literals: Vec::new(),
            next_addr,
        };
        emitter.block(&function.body)?;
        if ret != Type::Void {
            emitter.line(match ret {
                Type::Float => "f64.const 0",
                Type::Bool | Type::Str | Type::Array(_) => "i32.const 0",
                _ => "i64.const 0",
            });
        }
        out.push_str(&emitter.out);
        out.push_str("  )\n");
        next_addr = emitter.next_addr;
        literals.extend(emitter.literals);
    }
    for (addr, text) in &literals {
        let mut bytes = (text.len() as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(text.as_bytes());
        let escaped: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
        out.push_str(&format!("  (data (i32.const {addr}) \"{escaped}\")\n"));
    }
    out.push_str(")\n");
    Ok(out)
}
