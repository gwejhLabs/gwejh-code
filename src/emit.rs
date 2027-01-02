use crate::check::{split_mangled, Types};
use crate::diagnostic::{MapLocations, SourceMap};
use crate::syntax::*;
use std::collections::HashMap;
use std::fmt::Write;

/// Returns the generated C plus the system libraries reachable extern
/// (FFI) declarations need, in declaration order, deduplicated.
pub fn emit(
    program: &[Function],
    types: &Types,
    file: &[u8],
    map: &SourceMap,
    eval: bool,
) -> (String, Vec<String>, bool) {
    // Single-threaded proof for the register depth budget: no
    // async functions, no spawn sites, no extern callbacks that
    // could re-enter from a C thread. Such programs pass the
    // remaining call-depth budget as a hidden argument; threaded
    // programs keep the runtime counter (gc_enter/gc_leave).
    let single_thread = program.iter().all(|f| !f.is_async)
        && types.spawn_sites.is_empty()
        && types.externs.is_empty();
    let mut c = Emitter {
        single_thread,
        types,
        program: program.iter().map(|f| (f.name.as_str(), f)).collect(),
        enums: types.enums.iter().map(|d| (d.name.as_str(), d)).collect(),
        records: types
            .records
            .iter()
            .map(|decl| (decl.name.as_str(), decl))
            .collect(),
        locations: MapLocations::new(map.clone()),
        out: String::from(include_str!("../runtime/gw.h")),
        indent: 0,
        next_temp: 0,
        current_ret: Type::Void,
        current_captures: Vec::new(),
        current_boxed: Vec::new(),
        current_fn: String::new(),
        try_finally: Vec::new(),
        loop_try_depth: Vec::new(),
        chain_values: HashMap::new(),
        chain_level: false,
        unique_cache: HashMap::new(),
    };
    c.line(format!("\nconst char gc_file[] = {};", quoted_bytes(file)));
    c.record_helpers();

    // Dead-function elimination: importing a library must not make the
    // C compiler chew through every function in it. Only functions
    // reachable from main are declared and defined; the checker has
    // already validated the rest.
    let reachable = reachable(program);
    let mut libs: Vec<String> = Vec::new();
    let mut ffi = false;
    let reachable_externs: Vec<ExternDecl> = types
        .externs
        .iter()
        .filter(|decl| reachable.contains(decl.name.as_str()))
        .cloned()
        .collect();
    c.struct_types(&reachable_externs);
    for decl in &types.externs {
        if !reachable.contains(decl.name.as_str()) {
            continue;
        }
        ffi = true;
        c.extern_wrapper(decl);
        if let Some(lib) = &decl.lib {
            // std:sql's sqlite3 externs resolve through the
            // dlopen shim in extern_wrapper, never a link flag:
            // the program builds and starts without libsqlite3
            // and sql_open answers a clear err instead.
            if !(lib == "sqlite3" && sqlite_dlopen(decl))
                && !libs.contains(lib)
            {
                libs.push(lib.clone());
            }
        }
    }
    let program: Vec<&Function> = program
        .iter()
        .filter(|f| reachable.contains(f.name.as_str()))
        .collect();

    // Declare everything first, including mutually recursive functions.
    for f in &program {
        c.line(format!("{};", signature(f, types, single_thread)));
    }
    c.vtables(&reachable);
    c.thunks(&program);
    for f in &program {
        c.out.push('\n');
        c.next_temp = 0;
        c.current_ret = types.ret[&f.name].clone();
        c.current_fn = f.name.clone();
        c.current_captures = types.captures.get(&f.name).cloned().unwrap_or_default();
        c.current_boxed = types.boxed.get(&f.name).cloned().unwrap_or_default();
        c.try_finally.clear();
        c.loop_try_depth.clear();
        c.open(signature(f, types, single_thread));
        for ((name, _), ty) in f.args.iter().zip(&types.signatures[&f.name]) {
            if name != "_" && c.current_boxed.contains(name) {
                let cell = symbol("gw_c_", name);
                c.line(format!("gc_rec {cell} = gc_record(1);"));
                c.line(format!(
                    "{cell}[0].{} = {};",
                    slot_member(ty),
                    symbol("gw_v_", name)
                ));
            }
        }
        // `eval` shows the last value without touching the AST or moving
        // diagnostics. An explicit print() already returns void.
        match f.body.split_last() {
            Some((
                Stmt {
                    kind: StmtKind::Expr(e),
                    ..
                },
                rest,
            )) if eval && f.name == "main" && c.ty(e) != &Type::Void => {
                c.statements(rest);
                let print = c.call("print", std::slice::from_ref(e), 0, e.pos);
                c.line(format!("{print};"));
            }
            _ => c.statements(&f.body),
        }
        c.close();
    }

    c.out.push('\n');
    c.open("int main(int argc, char **argv)");
    c.line("gc_init(argc, argv);");
    // Allocation switches to the locked path at the first
    // extern call (gc_note_extern_call in every wrapper and at
    // variadic call sites), not here: before that call no
    // foreign thread can exist, so the lock-free bump is safe
    // and an extern program pays no mutex until it uses FFI.
    if single_thread {
        c.line("gw_f_main(0, gc_depth_limit);");
    } else {
        c.line("gw_f_main(0);");
    }
    c.line("gc_cleanup();");
    c.line("return 0;");
    c.close();
    (c.out, libs, ffi)
}

fn reachable(program: &[Function]) -> std::collections::HashSet<String> {
    fn expr(e: &Expr, out: &mut Vec<String>) {
        // Preorder, explicit stack: a long flat chain must not
        // recurse here either.
        walk_expr_preorder(e, &mut |node| match &node.kind {
            ExprKind::Call(name, _) => out.push(name.clone()),
            ExprKind::MethodCall(_, method, _, _) => {
                out.push(format!(".{method}"))
            }
            ExprKind::Var(name) => out.push(name.clone()),
            _ => {}
        });
    }
    fn stmts(body: &[Stmt], out: &mut Vec<String>) {
        for stmt in body {
            match &stmt.kind {
                StmtKind::Let(_, _, e) | StmtKind::Expr(e) | StmtKind::Return(Some(e))
                | StmtKind::Throw(e)
                | StmtKind::LetPattern(_, _, e) => expr(e, out),
                StmtKind::TryCatch(body, _, _, catch_body, finally_body) => {
                    stmts(body, out);
                    stmts(catch_body, out);
                    stmts(finally_body, out);
                }
                StmtKind::Provide(_, body) => stmts(body, out),
                StmtKind::Assign(target, _, e) => { expr(target, out); expr(e, out); }
                StmtKind::If(cond, yes, no) | StmtKind::IfLet(_, cond, yes, no, _) => {
                    expr(cond, out); stmts(yes, out); stmts(no, out);
                }
                StmtKind::While(cond, body) | StmtKind::For(_, cond, body)
                | StmtKind::ForPair(_, _, cond, body) => { expr(cond, out); stmts(body, out); }
                StmtKind::Match(subject, cases, otherwise) => {
                    expr(subject, out);
                    for (pattern, body) in cases { expr(pattern, out); stmts(body, out); }
                    stmts(otherwise, out);
                }
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }
    let by_name: HashMap<&str, &Function> = program.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec!["main".to_string()];
    while let Some(name) = stack.pop() {
        if let Some(method) = name.strip_prefix('.') {
            for candidate in by_name.keys() {
                if candidate.contains('.') && candidate.rsplit('.').next() == Some(method) {
                    stack.push(candidate.to_string());
                }
            }
            continue;
        }
        if !seen.insert(name.clone()) { continue; }
        if let Some(f) = by_name.get(name.as_str()) {
            let mut calls = Vec::new();
            stmts(&f.body, &mut calls);
            stack.extend(calls);
        }
    }
    seen
}

fn normalize_type(ty: &Type, types: &Types) -> Type {
    match ty {
        Type::Record(name) if types.enums.iter().any(|e| &e.name == name) => Type::Enum(name.clone()),
        Type::Array(item) => Type::Array(Box::new(normalize_type(item, types))),
        Type::Map(item) => Type::Map(Box::new(normalize_type(item, types))),
        Type::Optional(item) => Type::Optional(Box::new(normalize_type(item, types))),
        Type::Tuple(items) => Type::Tuple(items.iter().map(|i| normalize_type(i, types)).collect()),
        Type::Func(params, ret) => Type::Func(
            params.iter().map(|i| normalize_type(i, types)).collect(),
            Box::new(normalize_type(ret, types)),
        ),
        Type::Result(ok, err) => Type::Result(
            Box::new(normalize_type(ok, types)),
            Box::new(normalize_type(err, types)),
        ),
        other => other.clone(),
    }
}

fn c_type(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "gc_int",
        Type::Float => "gc_float",
        Type::Bool => "gc_bool",
        Type::Str | Type::Bytes => "gc_str",
        Type::Array(_) | Type::Optional(_) | Type::Result(..) => "gc_arr",
        Type::Record(_) | Type::Tuple(_) => "gc_rec",
        Type::Map(_) => "gc_map *",
        Type::Enum(_) => "gc_int",
        Type::Func(..) => "gc_rec",
        Type::Ptr(_) => "void *",
        Type::Void => "void",
    }
}

// Runtime tag for a future's result slot. A void future stores a
// dummy int (the thunk writes i = 0 and await discards it), so it
// borrows GC_INT; every other void use is rejected by the checker
// before emission and keeps hitting tag_of's unreachable arm.
fn future_tag(ty: &Type) -> &'static str {
    if *ty == Type::Void { "GC_INT" } else { tag_of(ty) }
}

fn tag_of(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "GC_INT",
        Type::Float => "GC_FLOAT",
        Type::Bool => "GC_BOOL",
        Type::Str => "GC_STR",
        Type::Bytes => "GC_BYTES",
        Type::Record(_) | Type::Tuple(_) => "GC_REC",
        Type::Map(_) => "GC_MAP",
        Type::Array(_) | Type::Optional(_) | Type::Result(..) => "GC_ARR",
        Type::Enum(_) => "GC_INT",
        Type::Func(..) => "GC_FUNC",
        Type::Ptr(_) => "GC_PTR",
        Type::Void => unreachable!("void has no runtime tag"),
    }
}

// Descriptor carrying a record's str/eq helpers, for values stored
// inside arrays and maps where the static type is erased to a tag.
fn aux_of(ty: &Type) -> String {
    match ty {
        // Future[T]/Channel[T] ride in record slots but have no
        // declared record descriptor; a NULL aux makes the
        // runtime print them as "record" and compare by identity.
        Type::Record(name)
            if name.starts_with("Future[") || name.starts_with("Channel[") =>
        {
            "0".into()
        }
        Type::Record(name) => format!("(void *)&{}", symbol("gw_desc_", name)),
        _ => "0".into(),
    }
}

// Tag/member for a channel element: channel[void] stores a dummy
// int, like a void future's result slot.
fn channel_tag(ty: &Type) -> &'static str {
    if *ty == Type::Void { "GC_INT" } else { tag_of(ty) }
}

fn channel_member(ty: &Type) -> &'static str {
    if *ty == Type::Void { "i" } else { slot_member(ty) }
}

fn slot_member(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "i",
        Type::Float => "f",
        Type::Bool => "b",
        Type::Str | Type::Bytes => "s",
        Type::Array(_) | Type::Optional(_) | Type::Result(..) => "a",
        Type::Record(_) | Type::Tuple(_) => "r",
        Type::Map(_) => "m",
        Type::Enum(_) => "i",
        Type::Func(..) | Type::Ptr(_) => "p",
        Type::Void => unreachable!("void cannot be stored"),
    }
}

fn element_type(ty: &Type) -> &Type {
    match ty {
        Type::Array(element) => element,
        // An array literal in an optional/result context carries
        // the wrapper type; its element is the wrapped array's.
        Type::Optional(inner) => element_type(inner),
        Type::Result(ok, _) => element_type(ok),
        _ => unreachable!("expected a checked array type"),
    }
}

// Escape the escape marker too, so that distinct source names never alias.
fn symbol(prefix: &str, name: &str) -> String {
    let mut result = String::from(prefix);
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() {
            result.push(b as char);
        } else {
            write!(result, "_{b:02x}").unwrap();
        }
    }
    result
}

fn signature(f: &Function, types: &Types, single_thread: bool) -> String {
    let ret = c_type(&types.ret[&f.name]);
    let name = symbol("gw_f_", &f.name);
    let mut parts = vec![String::from("void *gw_env")];
    if single_thread {
        parts.push(String::from("gc_int gw_depth"));
    }
    parts.extend(f.args.iter().zip(&types.signatures[&f.name]).enumerate().map(
        |(index, ((n, _), ty))| {
            // Repeated `_` parameters each need their own C name.
            let name = if n == "_" {
                format!("gw_v__discard{index}")
            } else {
                symbol("gw_v_", n)
            };
            format!("{} {}", c_type(ty), name)
        },
    ));
    let args = parts.join(", ");
    // Inline hint: small helpers fold into callers under the
    // release compiler; TinyCC ignores it and emits the function.
    // Recursive and address-taken functions still get a real body.
    format!("static inline {ret} {name}({args})")
}

fn quoted(s: &str) -> String {
    quoted_bytes(s.as_bytes())
}

/// A string literal as a compound literal with its codepoint count
/// folded in: no gc_string call and no scan per evaluation, which
/// is what a literal inside a loop paid under TinyCC (it does not
/// inline gc_string). Same value gc_string(quoted, len) produced.
fn str_literal(s: &str) -> String {
    format!("(gc_str){{{}, {}, 0, {}}}", quoted(s), s.len(), s.chars().count())
}

fn quoted_bytes(bytes: &[u8]) -> String {
    // Fixed-width octal preserves embedded NULs and UTF-8 bytes, and cannot
    // absorb a digit from the next byte or form a C99 trigraph.
    let mut result = String::from("\"");
    for byte in bytes {
        write!(result, "\\{byte:03o}").unwrap();
    }
    result.push('"');
    result
}

fn const_int(e: &Expr) -> Option<i64> {
    match &e.kind {
        ExprKind::Int(n) => Some(*n),
        ExprKind::Unary(op, operand) if op == "-" => const_int(operand)?.checked_neg(),
        _ => None,
    }
}

fn const_element(e: &Expr, element: &Type) -> Option<String> {
    match (element, &e.kind) {
        (Type::Int, _) => const_int(e).map(|n| {
            if n == i64::MIN {
                String::from("(-9223372036854775807LL - 1LL)")
            } else {
                format!("{n}LL")
            }
        }),
        (Type::Bool, ExprKind::Bool(b)) => Some(u8::from(*b).to_string()),
        (Type::Float, ExprKind::Float(v)) => Some(format!("{v:?}")),
        (Type::Float, ExprKind::Unary(op, operand)) if op == "-" => match &operand.kind {
            ExprKind::Float(v) => Some(format!("{:?}", -v)),
            _ => None,
        },
        (Type::Str, ExprKind::Str(text)) => Some(format!(
            "{{{}, {}, 0, {}}}",
            quoted(text),
            text.len(),
            text.chars().count()
        )),
        _ => None,
    }
}

struct Emitter<'a> {
    single_thread: bool,
    types: &'a Types,
    program: HashMap<&'a str, &'a Function>,
    enums: HashMap<&'a str, &'a EnumDecl>,
    records: HashMap<&'a str, &'a RecordDecl>,
    locations: MapLocations,
    out: String,
    indent: usize,
    next_temp: usize,
    current_ret: Type,
    current_captures: Vec<(String, Type)>,
    current_boxed: Vec<String>,
    current_fn: String,
    try_finally: Vec<Vec<Stmt>>,
    loop_try_depth: Vec<usize>,
    chain_values: HashMap<usize, String>,
    chain_level: bool,
    unique_cache: HashMap<(String, String), bool>,
}

struct UniqueScan {
    decls: usize,
    fresh: bool,
    bad: bool,
}

impl<'a> Emitter<'a> {
    fn enter(&mut self, pos: u64) {
        if self.single_thread {
            // Budget check only; the callee receives gw_depth - 1
            // (see the call sites), so no counter is written.
            self.line(format!("if (gw_depth <= 0) gc_too_deep({pos});"));
        } else {
            self.line(format!("gc_enter({pos});"));
        }
    }

    fn leave(&mut self) {
        if !self.single_thread {
            self.line("gc_leave();");
        }
    }

    // Safe-point preemption at loop back-edges (threaded
    // programs only, like gc_enter): one relaxed load per
    // iteration while no task is queued (volatile, so the
    // load is not hoisted and TinyCC needs no atomics);
    // gc_safepoint yields
    // only when this task's slice expired. Single-threaded
    // programs emit nothing, so their loops are unchanged.
    fn safepoint(&mut self) {
        if !self.single_thread {
            self.line(
                "if (gc_preempt_pending) gc_safepoint();",
            );
        }
    }

    // Hidden depth argument for a user-function call, if this
    // program carries the budget in a register.
    fn depth_arg(&self) -> Option<String> {
        self.single_thread.then(|| "gw_depth - 1".to_string())
    }

    // The int argument of a builtin str(int) call, for fusing
    // `s + str(n)` into one allocation. A user function or local
    // closure named str shadows the builtin and is not fused.
    // No calls, no assignment: safe to stage before reading the
    // assignment target in the append-in-place pattern.
    fn is_pure(e: &Expr) -> bool {
        let mut pure = true;
        walk_expr_preorder(e, &mut |node| {
            pure &= matches!(
                node.kind,
                ExprKind::Int(_)
                    | ExprKind::Float(_)
                    | ExprKind::Bool(_)
                    | ExprKind::Str(_)
                    | ExprKind::Var(_)
                    | ExprKind::Unary(_, _)
                    | ExprKind::Binary(_, _, _)
                    | ExprKind::Field(_, _)
            );
        });
        pure
    }

    fn str_int_arg<'e>(&self, e: &'e Expr) -> Option<&'e Expr> {
        if let ExprKind::Call(name, args) = &e.kind {
            if name == "str"
                && args.len() == 1
                && self.ty(&args[0]) == &Type::Int
                && !self.program.contains_key("str")
                && !self
                    .types
                    .local_calls
                    .contains_key(&(self.current_fn.clone(), e.pos))
            {
                return Some(&args[0]);
            }
        }
        None
    }

    // A map key of the form `prefix + str(n)` or `str(n) + suffix`:
    // returns (string part, int argument, int-first). Such a key
    // consumed directly by a map operation is built in a stack
    // buffer by the gc_map_*_concat_int runtime helpers instead
    // of arena-allocating a fresh string per insert/lookup.
    fn concat_int_key<'e>(
        &self,
        e: &'e Expr,
    ) -> Option<(&'e Expr, &'e Expr, bool)> {
        if let ExprKind::Binary(op, left, right) = &e.kind {
            if op == "+" {
                if self.ty(left) == &Type::Str {
                    if let Some(arg) = self.str_int_arg(right) {
                        return Some((left, arg, false));
                    }
                }
                if self.ty(right) == &Type::Str {
                    if let Some(arg) = self.str_int_arg(left) {
                        return Some((right, arg, true));
                    }
                }
            }
        }
        None
    }

    // Stage the two key parts in the original left-to-right
    // evaluation order; returns (string part, int argument).
    fn stage_concat_int_key(
        &mut self,
        part: &Expr,
        arg: &Expr,
        int_first: bool,
    ) -> (String, String) {
        if int_first {
            let n = self.stage(arg);
            let part = self.stage(part);
            (part, n)
        } else {
            let part = self.stage(part);
            let n = self.stage(arg);
            (part, n)
        }
    }


    // Unique-owner proof for the tip-free append/concat fast
    // paths: `name` is a fresh local (array/string literal
    // initializer, declared exactly once, not a parameter,
    // capture, or boxed cell) whose every occurrence in the
    // function is a self-append/self-concat or a read-only use
    // (len/sum/min/max/cumsum/print argument, index container,
    // iteration source, equality operand). Anything else --
    // aliasing assignment, passing, returning, storing,
    // capturing, shadowing -- disqualifies it, and the general
    // tip-checked path runs instead. Conservative by design:
    // a missed proof only costs the tip check.
    fn is_unique_local(&mut self, name: &str) -> bool {
        let key = (self.current_fn.clone(), name.to_string());
        if let Some(hit) = self.unique_cache.get(&key) {
            return *hit;
        }
        let result = self.prove_unique_local(name);
        self.unique_cache.insert(key, result);
        result
    }

    fn prove_unique_local(&self, name: &str) -> bool {
        if self.is_boxed(name)
            || self.current_captures.iter().any(|(n, _)| n == name)
        {
            return false;
        }
        let Some(func) = self.program.get(self.current_fn.as_str()) else {
            return false;
        };
        if func.args.iter().any(|(n, _)| n == name) {
            return false;
        }
        let mut scan = UniqueScan {
            decls: 0,
            fresh: false,
            bad: false,
        };
        self.scan_stmts(&func.body, name, &mut scan, 0);
        scan.decls == 1 && scan.fresh && !scan.bad
    }

    fn scan_stmts(
        &self,
        stmts: &[Stmt],
        name: &str,
        scan: &mut UniqueScan,
        depth: usize,
    ) {
        if depth > 512 {
            scan.bad = true;
            return;
        }
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Let(var, _, init) => {
                    if var == name {
                        scan.decls += 1;
                        scan.fresh = matches!(
                            init.kind,
                            ExprKind::Array(_) | ExprKind::Str(_)
                        );
                    }
                    self.scan_expr(init, name, scan, depth + 1);
                }
                StmtKind::LetPattern(vars, _, init) => {
                    if vars.iter().any(|v| v == name) {
                        scan.decls += 1;
                        scan.bad = true;
                    }
                    self.scan_expr(init, name, scan, depth + 1);
                }
                StmtKind::Assign(target, op, value) => {
                    let self_append = op.is_none()
                        && matches!(&target.kind,
                            ExprKind::Var(var) if var == name)
                        && matches!(&value.kind,
                            ExprKind::Call(callee, args)
                            if callee == "append"
                                && args.len() == 2
                                && matches!(&args[0].kind,
                                    ExprKind::Var(var) if var == name));
                    let self_concat = matches!(&target.kind,
                            ExprKind::Var(var) if var == name)
                        && (op.as_deref() == Some("+")
                            || matches!(&value.kind,
                                ExprKind::Binary(op2, left, _)
                                if op2 == "+"
                                    && matches!(&left.kind,
                                        ExprKind::Var(var)
                                        if var == name)));
                    if self_append {
                        if let ExprKind::Call(_, args) = &value.kind {
                            self.scan_expr(&args[1], name, scan, depth + 1);
                        }
                    } else if self_concat {
                        if op.is_some() {
                            self.scan_expr(value, name, scan, depth + 1);
                        } else if let ExprKind::Binary(_, _, right) =
                            &value.kind
                        {
                            self.scan_expr(right, name, scan, depth + 1);
                        }
                    } else {
                        self.scan_expr(target, name, scan, depth + 1);
                        self.scan_expr(value, name, scan, depth + 1);
                    }
                }
                StmtKind::If(cond, yes, no) => {
                    self.scan_expr(cond, name, scan, depth + 1);
                    self.scan_stmts(yes, name, scan, depth + 1);
                    self.scan_stmts(no, name, scan, depth + 1);
                }
                StmtKind::While(cond, body) => {
                    self.scan_expr(cond, name, scan, depth + 1);
                    self.scan_stmts(body, name, scan, depth + 1);
                }
                StmtKind::For(var, source, body) => {
                    if var == name {
                        scan.decls += 1;
                        scan.bad = true;
                    }
                    self.scan_source(source, name, scan, depth + 1);
                    self.scan_stmts(body, name, scan, depth + 1);
                }
                StmtKind::ForPair(a, b, source, body) => {
                    if a == name || b == name {
                        scan.decls += 1;
                        scan.bad = true;
                    }
                    self.scan_source(source, name, scan, depth + 1);
                    self.scan_stmts(body, name, scan, depth + 1);
                }
                StmtKind::Break | StmtKind::Continue => {}
                StmtKind::Match(subject, arms, otherwise) => {
                    self.scan_expr(subject, name, scan, depth + 1);
                    for (pattern, body) in arms {
                        self.scan_expr(pattern, name, scan, depth + 1);
                        self.scan_stmts(body, name, scan, depth + 1);
                    }
                    self.scan_stmts(otherwise, name, scan, depth + 1);
                }
                StmtKind::IfLet(var, expr, yes, no, _) => {
                    if var == name {
                        scan.decls += 1;
                        scan.bad = true;
                    }
                    self.scan_expr(expr, name, scan, depth + 1);
                    self.scan_stmts(yes, name, scan, depth + 1);
                    self.scan_stmts(no, name, scan, depth + 1);
                }
                StmtKind::Return(expr) => {
                    if let Some(expr) = expr {
                        self.scan_expr(expr, name, scan, depth + 1);
                    }
                }
                StmtKind::Expr(expr) | StmtKind::Throw(expr) => {
                    self.scan_expr(expr, name, scan, depth + 1);
                }
                StmtKind::TryCatch(body, var, _, catch, finally) => {
                    if var == name {
                        scan.decls += 1;
                        scan.bad = true;
                    }
                    self.scan_stmts(body, name, scan, depth + 1);
                    self.scan_stmts(catch, name, scan, depth + 1);
                    self.scan_stmts(finally, name, scan, depth + 1);
                }
                StmtKind::Provide(_, body) => {
                    self.scan_stmts(body, name, scan, depth + 1);
                }
            }
        }
    }

    // Iteration/comprehension source: reading the value itself
    // is safe, anything built from it is scanned normally.
    fn scan_source(
        &self,
        source: &Expr,
        name: &str,
        scan: &mut UniqueScan,
        depth: usize,
    ) {
        if matches!(&source.kind, ExprKind::Var(var) if var == name) {
            return;
        }
        self.scan_expr(source, name, scan, depth);
    }

    fn scan_expr(
        &self,
        e: &Expr,
        name: &str,
        scan: &mut UniqueScan,
        depth: usize,
    ) {
        if depth > 512 {
            scan.bad = true;
            return;
        }
        match &e.kind {
            ExprKind::Var(var) => {
                if var == name {
                    scan.bad = true;
                }
            }
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::NoneLit => {}
            ExprKind::Array(items) | ExprKind::Tuple(items)
            | ExprKind::Template(items) => {
                for item in items {
                    self.scan_expr(item, name, scan, depth + 1);
                }
            }
            ExprKind::Index(container, index) => {
                // Indexing reads an element; the container itself
                // is not aliased by the read.
                if !matches!(&container.kind,
                    ExprKind::Var(var) if var == name)
                {
                    self.scan_expr(container, name, scan, depth + 1);
                }
                self.scan_expr(index, name, scan, depth + 1);
            }
            ExprKind::Field(object, _)
            | ExprKind::OptField(object, _)
            | ExprKind::Await(object)
            | ExprKind::Move(object)
            | ExprKind::Borrow(object)
            | ExprKind::Spread(object)
            | ExprKind::Try(object)
            | ExprKind::Unary(_, object) => {
                self.scan_expr(object, name, scan, depth + 1);
            }
            ExprKind::Record(_, fields) => {
                for (_, value) in fields {
                    self.scan_expr(value, name, scan, depth + 1);
                }
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    self.scan_expr(key, name, scan, depth + 1);
                    self.scan_expr(value, name, scan, depth + 1);
                }
            }
            ExprKind::Binary(op, left, right) => {
                if op == "==" || op == "!=" {
                    // Equality reads both sides, aliases neither.
                    for side in [left, right] {
                        if !matches!(&side.kind,
                            ExprKind::Var(var) if var == name)
                        {
                            self.scan_expr(side, name, scan, depth + 1);
                        }
                    }
                } else {
                    self.scan_expr(left, name, scan, depth + 1);
                    self.scan_expr(right, name, scan, depth + 1);
                }
            }
            ExprKind::Choose(cond, yes, no) => {
                self.scan_expr(cond, name, scan, depth + 1);
                self.scan_expr(yes, name, scan, depth + 1);
                self.scan_expr(no, name, scan, depth + 1);
            }
            ExprKind::Call(callee, args) => {
                let read_only = matches!(
                    callee.as_str(),
                    "len" | "sum" | "min" | "max" | "cumsum" | "print"
                ) && !self.program.contains_key(callee.as_str())
                    && !self.types.local_calls.contains_key(&(
                        self.current_fn.clone(),
                        e.pos,
                    ));
                for arg in args {
                    if read_only
                        && matches!(&arg.kind,
                            ExprKind::Var(var) if var == name)
                    {
                        continue;
                    }
                    self.scan_expr(arg, name, scan, depth + 1);
                }
            }
            ExprKind::CallExpr(callee, args) => {
                self.scan_expr(callee, name, scan, depth + 1);
                for arg in args {
                    self.scan_expr(arg, name, scan, depth + 1);
                }
            }
            ExprKind::MethodCall(receiver, _, args, _) => {
                self.scan_expr(receiver, name, scan, depth + 1);
                for arg in args {
                    self.scan_expr(arg, name, scan, depth + 1);
                }
            }
            ExprKind::Slice(container, start, end) => {
                self.scan_expr(container, name, scan, depth + 1);
                if let Some(start) = start {
                    self.scan_expr(start, name, scan, depth + 1);
                }
                if let Some(end) = end {
                    self.scan_expr(end, name, scan, depth + 1);
                }
            }
            ExprKind::Comprehension(projection, var, source, pred) => {
                if var == name {
                    scan.decls += 1;
                    scan.bad = true;
                }
                self.scan_expr(projection, name, scan, depth + 1);
                self.scan_source(source, name, scan, depth + 1);
                if let Some(pred) = pred {
                    self.scan_expr(pred, name, scan, depth + 1);
                }
            }
            ExprKind::Reduce(_, projection, var, source, pred) => {
                if var == name {
                    scan.decls += 1;
                    scan.bad = true;
                }
                self.scan_expr(projection, name, scan, depth + 1);
                self.scan_source(source, name, scan, depth + 1);
                if let Some(pred) = pred {
                    self.scan_expr(pred, name, scan, depth + 1);
                }
            }
        }
    }

    fn line(&mut self, text: impl AsRef<str>) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text.as_ref());
        self.out.push('\n');
    }

    fn open(&mut self, header: impl AsRef<str>) {
        self.line(format!("{} {{", header.as_ref()));
        self.indent += 1;
    }

    fn close(&mut self) {
        self.indent -= 1;
        self.line("}");
    }

    fn ty(&self, e: &Expr) -> &'a Type {
        // Default-value expressions are checked under the callee's
        // name but emitted at the call site; fall back to any entry
        // with the same position for those.
        if let Some(ty) = self.types.expr.get(&(self.current_fn.clone(), e.pos)) {
            return ty;
        }
        self.types
            .expr
            .iter()
            .find(|((_, pos), _)| *pos == e.pos)
            .map(|(_, ty)| ty)
            .expect("checked expression type")
    }

    fn fresh(&mut self) -> String {
        let name = format!("gw_t_{}", self.next_temp);
        self.next_temp += 1;
        name
    }


    fn in_hierarchy(&self, name: &str) -> bool {
        self.records.get(name).is_some_and(|d| {
            d.parent.is_some()
                || self
                    .types
                    .records
                    .iter()
                    .any(|other| other.parent.as_deref() == Some(name))
        })
    }

    fn field_offset(&self, name: &str) -> usize {
        // Hierarchy records carry a vtable pointer in slot 0.
        usize::from(self.in_hierarchy(name))
    }

    fn vtables(&mut self, reachable: &std::collections::HashSet<String>) {
        for decl in &self.types.records {
            if decl.is_interface || !self.in_hierarchy(&decl.name) {
                continue;
            }
            let entries: Vec<String> = decl
                .methods
                .iter()
                .map(|method| {
                    let full = format!("{}.{}", decl.name, method);
                    if reachable.contains(full.as_str()) {
                        format!("(void *){}", symbol("gw_f_", &full))
                    } else {
                        "0".to_string()
                    }
                })
                .collect();
            self.line(format!(
                "static void *gw_vt_{}[] = {{{}}};",
                symbol("", &decl.name),
                entries.join(", ")
            ));
        }
        // Interface vtables for conversions that actually occur.
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (from, to) in self.types.coerce.values() {
            if let (Type::Record(from), Type::Record(to)) = (from, to) {
                if self.records.get(to.as_str()).is_some_and(|d| d.is_interface)
                    && !pairs.contains(&(from.clone(), to.clone()))
                {
                    pairs.push((from.clone(), to.clone()));
                }
            }
        }
        for (from, to) in pairs {
            let iface = self.records[to.as_str()];
            let entries: Vec<String> = iface
                .methods
                .iter()
                .map(|method| {
                    let full = format!("{from}.{method}");
                    if reachable.contains(full.as_str()) {
                        format!("(void *){}", symbol("gw_f_", &full))
                    } else {
                        "0".to_string()
                    }
                })
                .collect();
            self.line(format!(
                "static void *gw_vt_{}_{}[] = {{{}}};",
                symbol("", &from),
                symbol("", &to),
                entries.join(", ")
            ));
        }
    }

    // Dynamic dispatch call through a vtable: `table` is a C
    // expression for void**, `receiver` the object expression.
    fn dispatch_call(
        &mut self,
        table: &str,
        index: usize,
        receiver: String,
        params: &[Type],
        ret: &Type,
        args: &[Expr],
        pos: u64,
    ) -> String {
        let mut values = Vec::new();
        for arg in args {
            values.push(self.stage(arg));
        }
        let mut param_types = vec!["void *".to_string()];
        let mut call_values = vec!["0".to_string()];
        if let Some(depth) = self.depth_arg() {
            param_types.push("gc_int".to_string());
            call_values.push(depth);
        }
        param_types.push("gc_rec".to_string());
        param_types.extend(params.iter().map(|t| c_type(t).to_string()));
        call_values.push(receiver);
        call_values.extend(values);
        self.enter(pos);
        let call = format!(
            "(({} (*)({})) {table}[{index}])({})",
            c_type(ret),
            param_types.join(", "),
            call_values.join(", ")
        );
        if *ret == Type::Void {
            self.line(format!("{call};"));
            self.leave();
            "0".into()
        } else {
            let result = self.fresh();
            self.line(format!("{} {result} = {call};", c_type(ret)));
            self.leave();
            result
        }
    }


    fn thunks(&mut self, program: &[&Function]) {
        for f in program {
            if !f.is_async {
                continue;
            }
            let ret = self.types.ret[&f.name].clone();
            self.open(format!(
                "static gc_slot gw_async_thunk_{}(gc_rec gw_env)",
                symbol("", &f.name)
            ));
            let args: Vec<String> = self.types.signatures[&f.name]
                .iter()
                .enumerate()
                .map(|(i, ty)| format!("gw_env[{}].r[0].{}", i + 1, slot_member(ty)))
                .collect();
            let mut call_args = vec!["0".to_string()];
            call_args.extend(args);
            let call = format!("{}({})", symbol("gw_f_", &f.name), call_args.join(", "));
            if ret == Type::Void {
                self.line(format!("{call};"));
                self.line("gc_slot gw_s; gw_s.i = 0; return gw_s;");
            } else {
                self.line(format!("{} gw_v = {call};", c_type(&ret)));
                self.line(format!(
                    "gc_slot gw_s; gw_s.{} = gw_v; return gw_s;",
                    slot_member(&ret)
                ));
            }
            self.close();
        }
        for ((function, pos), ret) in &self.types.spawn_sites {
            self.open(format!(
                "static gc_slot gw_spawn_thunk_{}_{pos}(gc_rec gw_env)",
                symbol("", function)
            ));
            if *ret == Type::Void {
                self.line("((void (*)(void *))gw_env[0].p)(gw_env);");
                self.line("gc_slot gw_s; gw_s.i = 0; return gw_s;");
            } else {
                self.line(format!(
                    "{} gw_v = (({} (*)(void *))gw_env[0].p)(gw_env);",
                    c_type(ret),
                    c_type(ret)
                ));
                self.line(format!(
                    "gc_slot gw_s; gw_s.{} = gw_v; return gw_s;",
                    slot_member(ret)
                ));
            }
            self.close();
        }
    }

    fn field_index(&self, record: &str, field: &str) -> (usize, Type) {
        let decl = self.records[record];
        let index = decl
            .fields
            .iter()
            .position(|(name, _)| name == field)
            .expect("checked field");
        (
            index + self.field_offset(record),
            normalize_type(&decl.fields[index].1, self.types),
        )
    }

    // One str/eq helper pair per record, declared before use so records
    // may nest each other (and themselves through arrays/maps) freely.
    fn record_helpers(&mut self) {
        for decl in &self.types.records {
            let name = symbol("", &decl.name);
            self.line(format!("static gc_str gw_rec_str_{name}(gc_rec gw_r);"));
            self.line(format!(
                "static gc_bool gw_rec_eq_{name}(gc_rec gw_a, gc_rec gw_b);"
            ));
            self.line(format!(
                "static void gw_rec_append_{name}(gc_rec gw_r, gc_sb *gw_sb);"
            ));
            self.line(format!(
                "static const gc_rec_desc gw_desc_{name} = {{gw_rec_str_{name}, gw_rec_eq_{name}, gw_rec_append_{name}}};"
            ));
        }
        for decl in &self.types.records {
            let name = symbol("", &decl.name);
            self.out.push('\n');
            // Append into a scratch builder: one arena string for the
            // whole nested value instead of one per concat step.
            self.open(format!(
                "static void gw_rec_append_{name}(gc_rec gw_r, gc_sb *gw_sb)"
            ));
            self.line("if (!gc_str_enter()) { gc_sb_append(gw_sb, \"...\", 3); return; }");
            let head = format!("{}{{", decl.name);
            self.line(format!(
                "gc_sb_append(gw_sb, {}, {});",
                quoted(&head),
                head.len()
            ));
            for (i, (field, raw_ty)) in decl.fields.iter().enumerate() {
                let ty = &normalize_type(raw_ty, self.types);
                let label = if i == 0 {
                    format!("{field}: ")
                } else {
                    format!(", {field}: ")
                };
                self.line(format!(
                    "gc_sb_append(gw_sb, {}, {});",
                    quoted(&label),
                    label.len()
                ));
                let slot = i + self.field_offset(&decl.name);
                self.line(format!(
                    "gc_slot_str_append(gw_r[{slot}], {}, {}, gw_sb);",
                    tag_of(ty),
                    aux_of(ty)
                ));
            }
            self.line("gc_sb_append(gw_sb, \"}\", 1);");
            self.line("gc_str_leave();");
            self.close();
            self.open(format!("static gc_str gw_rec_str_{name}(gc_rec gw_r)"));
            self.line("gc_sb gw_sb;");
            self.line("gc_sb_init(&gw_sb);");
            self.line(format!("gw_rec_append_{name}(gw_r, &gw_sb);"));
            self.line("return gc_sb_finish(&gw_sb);");
            self.close();
            self.open(format!(
                "static gc_bool gw_rec_eq_{name}(gc_rec gw_a, gc_rec gw_b)"
            ));
            self.line("if (gw_a == gw_b) return 1;");
            let checks: Vec<String> = decl
                .fields
                .iter()
                .enumerate()
                .map(|(i, (_, ty))| {
                    let ty = normalize_type(ty, self.types);
                    let slot = i + self.field_offset(&decl.name);
                    format!(
                        "gc_slot_eq(gw_a[{slot}], gw_b[{slot}], {}, {})",
                        tag_of(&ty),
                        aux_of(&ty)
                    )
                })
                .collect();
            self.line(format!(
                "return {};",
                if checks.is_empty() { "1".to_string() } else { checks.join(" && ") }
            ));
            self.close();
        }
    }

    // One wrapper per reachable extern: the C prototype uses the
    // real ABI types, the wrapper speaks gc_* types and converts
    // str/ptr/record-struct/callback arguments. Variadic externs are
    // called directly at the call site (see call()).
    fn c_abi_type(&self, ty: &Type) -> String {
        match ty {
            Type::Int => "long long".into(),
            Type::Float => "double".into(),
            Type::Bool => "int".into(),
            Type::Str => "const char *".into(),
            Type::Ptr(_) => "void *".into(),
            Type::Record(name) => format!("gw_struct_{}", symbol("", name)),
            Type::Func(params, ret) => format!(
                "{} (*)({})",
                self.c_abi_type(ret),
                if params.is_empty() {
                    "void".to_string()
                } else {
                    params
                        .iter()
                        .map(|param| self.c_abi_type(param))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            ),
            Type::Void => "void".into(),
            _ => unreachable!("checked extern type"),
        }
    }

    fn c_abi_ret(&self, ty: &Type) -> String {
        // C int returns are sign-extended from eax; declaring long
        // long would read garbage upper bits.
        if *ty == Type::Int {
            "int".into()
        } else {
            self.c_abi_type(ty)
        }
    }

    fn struct_types(&mut self, decls: &[ExternDecl]) {
        let mut seen: Vec<String> = Vec::new();
        fn collect(
            ty: &Type,
            records: &HashMap<&str, &RecordDecl>,
            seen: &mut Vec<String>,
            out: &mut Vec<String>,
        ) {
            if let Type::Record(name) = ty {
                if seen.contains(name) {
                    return;
                }
                seen.push(name.clone());
                if let Some(decl) = records.get(name.as_str()) {
                    for (_, field) in &decl.fields {
                        collect(field, records, seen, out);
                    }
                    out.push(name.clone());
                }
            }
            if let Type::Func(params, ret) = ty {
                for param in params {
                    collect(param, records, seen, out);
                }
                collect(ret, records, seen, out);
            }
        }
        let mut order = Vec::new();
        for decl in decls {
            for (_, ty) in &decl.args {
                collect(ty, &self.records, &mut seen, &mut order);
            }
            collect(&decl.ret, &self.records, &mut seen, &mut order);
        }
        for name in order {
            let decl = self.records[name.as_str()];
            let sym = symbol("", &name);
            self.open(format!("typedef struct gw_struct_{sym}"));
            for (field, ty) in &decl.fields {
                self.line(format!(
                    "{} {};",
                    self.c_abi_type(ty),
                    symbol("", field)
                ));
            }
            self.indent -= 1;
            self.line(format!("}} gw_struct_{sym};"));
            // record -> struct
            self.open(format!(
                "static gw_struct_{sym} gw_to_struct_{sym}(gc_rec gw_r)"
            ));
            self.line(format!("gw_struct_{sym} gw_s;"));
            for (i, (field, ty)) in decl.fields.iter().enumerate() {
                let slot = i + self.field_offset(&name);
                let value = match ty {
                    Type::Record(inner) => format!(
                        "gw_to_struct_{}(gw_r[{slot}].r)",
                        symbol("", inner)
                    ),
                    Type::Str => format!("gc_cstr_alloc(gw_r[{slot}].s)"),
                    _ => format!("gw_r[{slot}].{}", slot_member(ty)),
                };
                self.line(format!("gw_s.{} = {value};", symbol("", field)));
            }
            self.line("return gw_s;");
            self.close();
            // struct -> record
            self.open(format!(
                "static gc_rec gw_from_struct_{sym}(gw_struct_{sym} gw_s)"
            ));
            self.line(format!(
                "gc_rec gw_r = gc_record({});",
                decl.fields.len() + self.field_offset(&name)
            ));
            for (i, (field, ty)) in decl.fields.iter().enumerate() {
                let slot = i + self.field_offset(&name);
                let value = match ty {
                    Type::Record(inner) => format!(
                        "gw_from_struct_{}(gw_s.{})",
                        symbol("", inner),
                        symbol("", field)
                    ),
                    Type::Str => {
                        format!("gc_from_cstr(gw_s.{})", symbol("", field))
                    }
                    _ => format!("gw_s.{}", symbol("", field)),
                };
                self.line(format!(
                    "gw_r[{slot}].{} = {value};",
                    slot_member(ty)
                ));
            }
            self.line("return gw_r;");
            self.close();
        }
    }

    fn extern_wrapper(&mut self, decl: &ExternDecl) {
        let fixed = if decl.variadic {
            decl.args.len().saturating_sub(1)
        } else {
            decl.args.len()
        };
        // Callback trampoline pool: GW_CB_SLOTS distinct
        // trampolines over one shared implementation, so nested
        // or concurrent calls to the same extern claim separate
        // closure slots (gc_cb_claim) instead of overwriting one
        // shared slot. Claimed/pinned closures are GC roots, so
        // a closure that escaped to foreign code survives
        // collection before its first callback.
        for (i, (_, ty)) in decl.args.iter().take(fixed).enumerate() {
            if let Type::Func(params, ret) = ty {
                let base = format!("gw_cb_{}_{i}", symbol("", &decl.name));
                self.line(format!("static gc_cb_pool {base}_pool;"));
                let param_list: Vec<String> = params
                    .iter()
                    .enumerate()
                    .map(|(j, param)| {
                        format!("{} gw_a{j}", self.c_abi_type(param))
                    })
                    .collect();
                let impl_params = if param_list.is_empty() {
                    "int gw_slot".to_string()
                } else {
                    format!("int gw_slot, {}", param_list.join(", "))
                };
                self.open(format!(
                    "static {} {base}_impl({impl_params})",
                    self.c_abi_type(ret)
                ));
                // A foreign FFI thread may enter here before any
                // spawn: gc_cb_enter notes it before conversion
                // allocates, so collection stays off (its stack
                // is not scanned).
                self.line(format!(
                    "gc_rec gw_closure = gc_cb_enter(&{base}_pool, gw_slot);"
                ));
                let mut call_args = vec!["gw_closure".to_string()];
                for (j, param) in params.iter().enumerate() {
                    call_args.push(match param {
                        Type::Str => format!("gc_from_cstr(gw_a{j})"),
                        Type::Record(name) => format!(
                            "gw_from_struct_{}(gw_a{j})",
                            symbol("", name)
                        ),
                        _ => format!("gw_a{j}"),
                    });
                }
                let mut param_types = vec!["void *".to_string()];
                param_types.extend(params.iter().map(|param| c_type(param).to_string()));
                let call = format!(
                    "(({} (*)({})) gw_closure[0].p)({})",
                    c_type(ret),
                    param_types.join(", "),
                    call_args.join(", ")
                );
                if **ret == Type::Void {
                    self.line(format!("{call};"));
                    self.line(format!(
                        "gc_cb_leave(&{base}_pool, gw_slot);"
                    ));
                } else {
                    let converted = match &**ret {
                        Type::Str => format!("gc_cstr_alloc({call})"),
                        Type::Record(name) => format!(
                            "gw_to_struct_{}({call})",
                            symbol("", name)
                        ),
                        Type::Bool => format!("({call} ? 1 : 0)"),
                        _ => call,
                    };
                    self.line(format!(
                        "{} gw_ret = {converted};",
                        self.c_abi_type(ret)
                    ));
                    self.line(format!(
                        "gc_cb_leave(&{base}_pool, gw_slot);"
                    ));
                    self.line("return gw_ret;".to_string());
                }
                self.close();
                let stub_params = if param_list.is_empty() {
                    "void".to_string()
                } else {
                    param_list.join(", ")
                };
                let stub_args: Vec<String> = (0..params.len())
                    .map(|j| format!("gw_a{j}"))
                    .collect();
                let mut table = Vec::new();
                for slot in 0..32 {
                    let args = if stub_args.is_empty() {
                        format!("{slot}")
                    } else {
                        format!("{slot}, {}", stub_args.join(", "))
                    };
                    if **ret == Type::Void {
                        self.line(format!(
                            "static void {base}_{slot}({stub_params}) {{ {base}_impl({args}); }}"
                        ));
                    } else {
                        self.line(format!(
                            "static {} {base}_{slot}({stub_params}) {{ return {base}_impl({args}); }}",
                            self.c_abi_type(ret)
                        ));
                    }
                    table.push(format!("(void *){base}_{slot}"));
                }
                self.line(format!(
                    "static void *{base}_table[GW_CB_SLOTS] = {{ {} }};",
                    table.join(", ")
                ));
            }
        }
        let mut params: Vec<String> = decl
            .args
            .iter()
            .take(fixed)
            .map(|(_, ty)| self.c_abi_type(ty))
            .collect();
        if decl.variadic {
            params.push("...".into());
        }
        let params = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        if decl.lib.as_deref() == Some("sqlite3")
            && sqlite_dlopen(decl)
        {
            self.sqlite_shim(decl, &params);
        } else {
            self.line(format!(
                "{} {}({});",
                self.c_abi_ret(&decl.ret),
                decl.name,
                params
            ));
        }
        if decl.variadic {
            return; // called directly at call sites
        }
        let wrapper_args = decl
            .args
            .iter()
            .enumerate()
            .map(|(index, (name, ty))| {
                let name = if name == "_" {
                    format!("gw_v__discard{index}")
                } else {
                    symbol("gw_v_", name)
                };
                format!("{} {}", c_type(ty), name)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let wrapper_args = if wrapper_args.is_empty() {
            "void *gw_env".to_string()
        } else {
            format!("void *gw_env, {wrapper_args}")
        };
        self.open(format!(
            "static {} {}({})",
            c_type(&decl.ret),
            symbol("gw_x_", &decl.name),
            wrapper_args
        ));
        // Extern calls are native code: the process
        // capability gates them before anything foreign runs.
        self.line("gc_sandbox_require_process();".to_string());
        self.line("gc_note_extern_call();".to_string());
        let has_callback = decl
            .args
            .iter()
            .any(|(_, ty)| matches!(ty, Type::Func(..)));
        let mut call_args = Vec::new();
        let mut frees = Vec::new();
        let mut releases = Vec::new();
        for (i, (name, ty)) in decl.args.iter().enumerate() {
            let var = if name == "_" {
                format!("gw_v__discard{i}")
            } else {
                symbol("gw_v_", name)
            };
            match ty {
                Type::Str => {
                    let tmp = self.fresh();
                    self.line(format!("char *{tmp} = gc_cstr_alloc({var});"));
                    frees.push(tmp.clone());
                    call_args.push(tmp);
                }
                Type::Bool => call_args.push(format!("({var} ? 1 : 0)")),
                Type::Record(record) => call_args.push(format!(
                    "gw_to_struct_{}({var})",
                    symbol("", record)
                )),
                Type::Func(..) => {
                    let base = format!("gw_cb_{}_{i}", symbol("", &decl.name));
                    let slot = format!("{base}_slot");
                    self.line(format!(
                        "int {slot} = gc_cb_claim(&{base}_pool, {var});"
                    ));
                    releases.push(format!(
                        "gc_cb_release(&{base}_pool, {slot});"
                    ));
                    call_args.push(format!(
                        "(({}) {base}_table[{slot}])",
                        self.c_abi_type(ty)
                    ));
                }
                _ => call_args.push(var),
            }
        }
        // With a callback in the signature the foreign side may
        // retain a str copy and read it on another thread after
        // this wrapper returns, so pin copies instead of freeing
        // them; without a callback the call is the only reader.
        let dispose = |free: &String| {
            if has_callback {
                format!("gc_cstr_pin({free});")
            } else {
                format!("gc_cstr_free({free});")
            }
        };
        let call = format!("{}({})", decl.name, call_args.join(", "));
        if decl.ret == Type::Void {
            self.line(format!("{call};"));
            for release in &releases {
                self.line(release.clone());
            }
            for free in &frees {
                self.line(dispose(free));
            }
            self.close();
            return;
        }
        let tmp = self.fresh();
        self.line(format!("{} {tmp} = {call};", self.c_abi_ret(&decl.ret)));
        let converted = match &decl.ret {
            Type::Str => format!("gc_from_cstr({tmp})"),
            Type::Bool => format!("{tmp} != 0"),
            Type::Record(name) => {
                format!("gw_from_struct_{}({tmp})", symbol("", name))
            }
            _ => tmp.clone(),
        };
        let out = self.fresh();
        self.line(format!("{} {out} = {converted};", c_type(&decl.ret)));
        for release in &releases {
            self.line(release.clone());
        }
        for free in &frees {
            self.line(dispose(free));
        }
        self.line(format!("return {out};"));
        self.close();
    }

    /// The std:sql sqlite3 shim: dlopen libsqlite3 by runtime
    /// soname (GW_LIBSQLITE3, when set, names the one library
    /// to load, e.g. a bundled copy) instead of linking it.
    /// A missing library returns the failure value the std:sql
    /// source already handles -- sqlite3_open returns -1, which
    /// sql_open maps to its clear unavailable err, the count/id
    /// readers return 0, column_text a null pointer, other int
    /// results 1
    /// (SQLITE_ERROR) -- never exit(1). The load goes through
    /// the runtime's gc_dl_open/gc_dl_sym (dlopen on POSIX,
    /// LoadLibraryA on Windows), so the shim works on Windows
    /// too; the selfhost mirror in
    /// selfhost/emit/objects-ffi-callback-error.gw still spells
    /// dlopen behind an _WIN32 guard until the seed runtime
    /// ports (see check-seed-windows-inventory.sh).
    fn sqlite_shim(&mut self, decl: &ExternDecl, params: &str) {
        let ret = self.c_abi_ret(&decl.ret);
        let args: Vec<String> = (0..decl.args.len())
            .map(|i| format!("gw_p{i}"))
            .collect();
        let named: Vec<String> = decl
            .args
            .iter()
            .enumerate()
            .map(|(i, (_, ty))| format!("{} gw_p{i}", self.c_abi_type(ty)))
            .collect();
        let named = if named.is_empty() {
            "void".to_string()
        } else {
            named.join(", ")
        };
        let fail = match &decl.ret {
            Type::Void => "return;".to_string(),
            Type::Ptr(_) => "return 0;".to_string(),
            Type::Str => "return \"\";".to_string(),
            Type::Float => "return 0;".to_string(),
            Type::Bool => "return 0;".to_string(),
            _ if decl.name == "sqlite3_open" => "return -1;".to_string(),
            _ if decl.name == "sqlite3_column_count"
                || decl.name == "sqlite3_bind_parameter_count"
                || decl.name == "sqlite3_last_insert_rowid" =>
            {
                "return 0;".to_string()
            }
            _ => "return 1;".to_string(),
        };
        let call = format!("real({})", args.join(", "));
        let tail = if decl.ret == Type::Void {
            format!("{call};")
        } else {
            format!("return {call};")
        };
        self.line("char *getenv(const char *);".to_string());
        self.line("void *gc_dl_open(const char *);".to_string());
        self.line("void *gc_dl_sym(void *, const char *);".to_string());
        self.open(format!("static {ret} {}({named})", decl.name));
        self.line(format!(
            "static {ret} (*real)({params}) = 0;"
        ));
        self.open("if (!real)".to_string());
        self.line("void *gw_h = 0;".to_string());
        self.line(
            "const char *gw_env = getenv(\"GW_LIBSQLITE3\");"
                .to_string(),
        );
        self.open("if (gw_env && *gw_env)".to_string());
        self.line("gw_h = gc_dl_open(gw_env);".to_string());
        self.close();
        self.open("else".to_string());
        self.line(
            "const char *gw_names[] = { \"sqlite3.dll\", \
             \"libsqlite3-0.dll\", \"libsqlite3.so.0\", \
             \"libsqlite3.so\", \"libsqlite3.0.dylib\", \
             \"libsqlite3.dylib\", \
             \"/opt/homebrew/opt/sqlite/lib/libsqlite3.dylib\", \
             \"/usr/local/opt/sqlite/lib/libsqlite3.dylib\", 0 };"
                .to_string(),
        );
        self.open("for (int gw_i = 0; gw_names[gw_i] && !gw_h; gw_i++)".to_string());
        self.line("gw_h = gc_dl_open(gw_names[gw_i]);".to_string());
        self.close();
        self.close();
        self.open("if (gw_h)".to_string());
        self.line(format!(
            "real = ({ret} (*)({params}))gc_dl_sym(gw_h, \"{}\");",
            decl.name
        ));
        self.close();
        self.open("if (!real)".to_string());
        self.line(fail);
        self.close();
        self.close();
        self.line(tail);
        self.close();
    }

    fn open_for(&mut self, name: &str, source: &Expr) {
        self.open_for_pair(None, name, source);
    }

    fn open_for_pair(&mut self, index_name: Option<&str>, name: &str, source: &Expr) {
        // `for i in range(a, b)` counts directly instead of building
        // a lazy-range array and tag-checking every element. Bounds
        // are staged once; the length subtraction keeps gc_range's
        // overflow trap for spans wider than an int.
        if let ExprKind::Call(callee, args) = &source.kind {
            if callee == "range"
                && (args.len() == 1 || args.len() == 2)
                && !self.program.contains_key("range")
                && !self
                    .types
                    .local_calls
                    .contains_key(&(self.current_fn.clone(), source.pos))
            {
                let (first, end) = if args.len() == 1 {
                    ("0".to_string(), self.stage(&args[0]))
                } else {
                    let first = self.stage(&args[0]);
                    let end = self.stage(&args[1]);
                    (first, end)
                };
                let pos = self.locations.packed(source.pos);
                let len = self.fresh();
                self.line(format!(
                    "gc_int {len} = {end} > {first} ? gc_sub_fast({end}, {first}, {pos}) : 0;"
                ));
                let _ = len;
                let var = if name == "_" {
                    self.fresh()
                } else {
                    symbol("gw_v_", name)
                };
                self.open(format!(
                    "for (gc_int {var} = {first}; {var} < {end}; ++{var})"
                ));
                if let Some(index_name) = index_name {
                    if index_name != "_" {
                        self.line(format!(
                            "gc_int {} = {var} - {first};",
                            symbol("gw_v_", index_name)
                        ));
                        self.box_declared(index_name, &Type::Int);
                    }
                }
                self.box_declared(name, &Type::Int);
                return;
            }
        }
        // Snapshot the iterable once, even if the body reassigns it.
        // Iterating a map snapshots its keys in insertion order.
        let array = if matches!(self.ty(source), Type::Map(_)) {
            let map = self.stage(source);
            let keys = self.fresh();
            self.line(format!("gc_arr {keys} = gc_map_keys({map});"));
            keys
        } else {
            self.stage(source)
        };
        let i = self.fresh();
        let var = if name == "_" {
            self.fresh()
        } else {
            symbol("gw_v_", name)
        };
        let element = match self.ty(source) {
            Type::Map(_) => Type::Str,
            ty => element_type(ty).clone(),
        };
        let element = &element;
        self.open(format!("for (gc_int {i} = 0; {i} < {array}.len; ++{i})"));
        if let Some(index_name) = index_name {
            if index_name != "_" {
                self.line(format!("gc_int {} = {i};", symbol("gw_v_", index_name)));
                self.box_declared(index_name, &Type::Int);
            }
        }
        if element == &Type::Int {
            // Integer arrays can also be lazy ranges with no backing data.
            self.line(format!("gc_int {var} = gc_get_int({array}, {i});"));
        } else {
            let ty = c_type(element);
            self.line(format!("{ty} {var} = (({ty} *){array}.data)[{i}];"));
        }
        let element = element.clone();
        self.box_declared(name, &element);
    }


    fn is_boxed(&self, name: &str) -> bool {
        self.current_boxed.iter().any(|n| n == name)
    }

    // C lvalue for a local variable: a heap cell slot when boxed or
    // captured, the plain C variable otherwise.
    fn var_place(&self, name: &str, ty: &Type) -> String {
        if let Some(index) = self.current_captures.iter().position(|(n, _)| n == name) {
            return format!(
                "((gc_rec)gw_env)[{}].r[0].{}",
                index + 1,
                slot_member(ty)
            );
        }
        if self.is_boxed(name) {
            return format!("{}[0].{}", symbol("gw_c_", name), slot_member(ty));
        }
        symbol("gw_v_", name)
    }

    // Declare a local with an already-staged value expression.
    fn declare(&mut self, name: &str, ty: &Type, value: &str) {
        if name == "_" {
            // Discard: evaluate the value, bind nothing.
            self.line(format!("(void)({value});"));
        } else if self.is_boxed(name) {
            let cell = symbol("gw_c_", name);
            self.line(format!("gc_rec {cell} = gc_record(1);"));
            self.line(format!("{cell}[0].{} = {value};", slot_member(ty)));
        } else {
            self.line(format!("{} {} = {value};", c_type(ty), symbol("gw_v_", name)));
        }
    }

    // Box an already-declared plain C variable (loop variables).
    fn box_declared(&mut self, name: &str, ty: &Type) {
        if name != "_" && self.is_boxed(name) {
            let cell = symbol("gw_c_", name);
            self.line(format!("gc_rec {cell} = gc_record(1);"));
            self.line(format!(
                "{cell}[0].{} = {};",
                slot_member(ty),
                symbol("gw_v_", name)
            ));
        }
    }


    // Run finally blocks for try frames above `depth`, innermost
    // first, popping their exception frames. Used by return/break/
    // continue leaving a try block.
    fn leave_tries(&mut self, depth: usize) {
        while self.try_finally.len() > depth {
            let finally_body = self.try_finally.pop().unwrap();
            self.line("gc_exc_pop();");
            self.statements(&finally_body);
        }
    }

    fn statements(&mut self, body: &[Stmt]) {
        for stmt in body {
            match &stmt.kind {
                StmtKind::Let(name, _, e) => {
                    let value = self.expr(e);
                    let ty = self.ty(e).clone();
                    self.declare(name, &ty, &value);
                }
                StmtKind::Assign(target, op, e) => self.assign(target, op.as_deref(), e),
                StmtKind::If(cond, yes, no) => {
                    let test = self.expr(cond);
                    self.open(format!("if ({test})"));
                    self.statements(yes);
                    self.close();
                    if !no.is_empty() {
                        self.open("else");
                        self.statements(no);
                        self.close();
                    }
                }
                StmtKind::While(cond, body) => {
                    // All the condition's temporaries must run on every test.
                    self.open("for (;;)");
                    let test = self.expr(cond);
                    self.line(format!("if (!({test})) break;"));
                    self.safepoint();
                    self.loop_try_depth.push(self.try_finally.len());
                    self.statements(body);
                    self.loop_try_depth.pop();
                    self.close();
                }
                StmtKind::For(name, source, body) => {
                    self.open_for(name, source);
                    self.safepoint();
                    self.loop_try_depth.push(self.try_finally.len());
                    self.statements(body);
                    self.loop_try_depth.pop();
                    self.close();
                }
                StmtKind::ForPair(index_name, name, source, body) => {
                    self.open_for_pair(Some(index_name), name, source);
                    self.safepoint();
                    self.loop_try_depth.push(self.try_finally.len());
                    self.statements(body);
                    self.loop_try_depth.pop();
                    self.close();
                }
                StmtKind::Break => {
                    let depth = self.loop_try_depth.last().copied().unwrap_or(0);
                    self.leave_tries(depth);
                    self.line("break;");
                }
                StmtKind::Continue => {
                    let depth = self.loop_try_depth.last().copied().unwrap_or(0);
                    self.leave_tries(depth);
                    self.line("continue;");
                }
                StmtKind::Match(subject, cases, otherwise) => {
                    let subject_ty = self.ty(subject).clone();
                    let value = self.stage(subject);
                    let pos = self.locations.packed(stmt.pos);
                    for (pattern, body) in cases {
                        if let Some((kind, name, _)) = match_binding(pattern) {
                            // Optional/result layout: none is len 0,
                            // some/ok is len 1, err is len 2, and
                            // the payload sits at index 0 (as in
                            // if-let / if-ok above).
                            let inner = match (kind, &subject_ty) {
                                ("some", Type::Optional(inner)) => (**inner).clone(),
                                ("ok", Type::Result(ok, _)) => (**ok).clone(),
                                ("err", Type::Result(_, err)) => (**err).clone(),
                                _ => unreachable!("checked binding match case"),
                            };
                            let test = match kind {
                                "some" => format!("{value}.len > 0"),
                                "ok" => format!("{value}.len == 1"),
                                _ => format!("{value}.len == 2"),
                            };
                            self.open(format!("if ({test})"));
                            let bound = if inner == Type::Int {
                                format!("gc_get_int({value}, 0)")
                            } else {
                                format!("(({} *){value}.data)[0]", c_type(&inner))
                            };
                            self.declare(name, &inner, &bound);
                            self.statements(body);
                            self.close();
                            self.open("else");
                            continue;
                        }
                        let pattern_value = self.stage(pattern);
                        let equal = self.apply_op("==", &value, &pattern_value, &subject_ty, pos);
                        self.open(format!("if ({equal})"));
                        self.statements(body);
                        self.close();
                        self.open("else");
                    }
                    self.statements(otherwise);
                    for _ in cases { self.close(); }
                }
                StmtKind::LetPattern(names, record_pattern, e) => {
                    let source_ty = self.ty(e).clone();
                    let value = self.stage(e);
                    let pos = self.locations.packed(stmt.pos);
                    for (index, name) in names.iter().enumerate() {
                        let (ty, value) = if *record_pattern {
                            let Type::Record(record) = &source_ty else { unreachable!() };
                            let (field_index, field_ty) = self.field_index(record, name);
                            (field_ty.clone(), format!("{value}[{field_index}].{}", slot_member(&field_ty)))
                        } else if let Type::Tuple(items) = &source_ty {
                            let item = items[index].clone();
                            let text = format!("{value}[{index}].{}", slot_member(&item));
                            (item, text)
                        } else if let Type::Array(item) = &source_ty {
                            let item = (**item).clone();
                            let text = if item == Type::Int {
                                format!("gc_index_int({value}, {index}, {pos})")
                            } else {
                                format!("*({} *)gc_index({value}, {index}, {pos})", c_type(&item))
                            };
                            (item, text)
                        } else { unreachable!("checked destructuring") };
                        self.declare(name, &ty, &value);
                    }
                }
                StmtKind::IfLet(name, source, yes, no, is_ok) => {
                    let source_ty = self.ty(source).clone();
                    let value = self.stage(source);
                    let inner = match &source_ty {
                        Type::Optional(inner) => (**inner).clone(),
                        Type::Result(ok, _) => (**ok).clone(),
                        _ => unreachable!("checked if let"),
                    };
                    let test = if *is_ok { format!("{value}.len == 1") } else { format!("{value}.len > 0") };
                    self.open(format!("if ({test})"));
                    let bound = if inner == Type::Int {
                        format!("gc_get_int({value}, 0)")
                    } else {
                        format!("(({} *){value}.data)[0]", c_type(&inner))
                    };
                    self.declare(name, &inner, &bound);
                    self.statements(yes);
                    self.close();
                    if !no.is_empty() {
                        self.open("else");
                        self.statements(no);
                        self.close();
                    }
                }
                StmtKind::Return(None) => {
                    self.leave_tries(0);
                    self.line("return;");
                }
                StmtKind::Return(Some(e)) => {
                    let value = self.stage(e);
                    let void = self.ty(e) == &Type::Void;
                    self.leave_tries(0);
                    if void {
                        self.line("return;");
                    } else {
                        self.line(format!("return {value};"));
                    }
                }
                StmtKind::Provide(_, body) => {
                    self.statements(body);
                }
                StmtKind::Throw(e) => {
                    let ty = self.ty(e).clone();
                    let value = self.stage(e);
                    let slot = self.fresh();
                    let pos = self.locations.packed(stmt.pos);
                    self.line(format!("gc_slot {slot};"));
                    self.line(format!("{slot}.{} = {value};", slot_member(&ty)));
                    self.line(format!(
                        "gc_throw({slot}, {}, {}, {pos});",
                        tag_of(&ty),
                        aux_of(&ty)
                    ));
                }
                StmtKind::TryCatch(body, name, ty, catch_body, finally_body) => {
                    let frame = self.fresh();
                    self.line(format!("gc_exc_frame {frame};"));
                    self.line(format!("gc_exc_push(&{frame});"));
                    self.open(format!("if (gc_setjmp(&{frame}.buf) == 0)"));
                    self.try_finally.push(finally_body.clone());
                    self.statements(body);
                    self.try_finally.pop();
                    self.line("gc_exc_pop();");
                    self.close();
                    self.open("else");
                    self.line("gc_exc_pop();");
                    match ty {
                        Some(catch_ty) => {
                            self.open(format!(
                                "if ({frame}.tag != {} || {frame}.aux != {})",
                                tag_of(catch_ty),
                                aux_of(catch_ty)
                            ));
                            self.statements(finally_body);
                            let pos = self.locations.packed(stmt.pos);
                            self.line(format!(
                                "gc_throw({frame}.value, {frame}.tag, {frame}.aux, {pos});"
                            ));
                            self.close();
                            let bound =
                                format!("{frame}.value.{}", slot_member(catch_ty));
                            self.declare(name, catch_ty, &bound);
                        }
                        None => {
                            let bound = format!(
                                "gc_slot_str({frame}.value, {frame}.tag, {frame}.aux)"
                            );
                            self.declare(name, &Type::Str, &bound);
                        }
                    }
                    self.statements(catch_body);
                    self.close();
                    self.statements(finally_body);
                }
                StmtKind::Expr(e) => {
                    let value = self.expr(e);
                    self.line(format!("(void)({value});"));
                }
            }
        }
    }

    // Assignment evaluates the target chain, then (for compound ops)
    // reads the current value, then the right-hand side: left to right,
    // each part exactly once.
    fn assign(&mut self, target: &Expr, op: Option<&str>, e: &Expr) {
        let pos = self.locations.packed(target.pos);
        let ty = self.ty(target).clone();
        match &target.kind {
            ExprKind::Var(name) => {
                let place = self.var_place(name, &ty);
                // xs = append(xs, pure) appends in place instead of
                // copying the array header out and back. The element
                // must be pure: it is staged before the append reads
                // xs, where the general path snapshots xs first.
                if op.is_none() {
                    if let ExprKind::Call(callee, args) = &e.kind {
                        if callee == "append"
                            && args.len() == 2
                            && matches!(&args[0].kind, ExprKind::Var(inner) if inner == name)
                            && matches!(ty, Type::Array(_))
                            && !self.program.contains_key("append")
                            && !self.types.local_calls.contains_key(&(
                                self.current_fn.clone(),
                                e.pos,
                            ))
                            && Self::is_pure(&args[1])
                        {
                            let element = element_type(&ty).clone();
                            let elem = self.stage(&args[1]);
                            let unique = if self.is_unique_local(name) {
                                "_unique"
                            } else {
                                ""
                            };
                            if element == Type::Int {
                                self.line(format!(
                                    "gc_append_int_inplace{unique}(&{place}, {elem});"
                                ));
                            } else {
                                self.line(format!(
                                    "gc_append_inplace{unique}(&{place}, &{elem}, {});",
                                    tag_of(&element)
                                ));
                            }
                            return;
                        }
                    }
                }
                // s = s + pure / s += pure / s += str(n) in place.
                // The right side is staged before s is read, so it
                // must be pure (no call that could reassign s).
                if ty == Type::Str {
                    let rhs = match (op, &e.kind) {
                        (Some("+"), _) => Some(e),
                        (None, ExprKind::Binary(op2, left, right))
                            if op2 == "+"
                                && matches!(&left.kind, ExprKind::Var(inner) if inner == name) =>
                        {
                            Some(&**right)
                        }
                        _ => None,
                    };
                    if let Some(rhs) = rhs {
                        if let Some(arg) =
                            self.str_int_arg(rhs).map(|a| a.clone())
                        {
                            if Self::is_pure(&arg) {
                                let n = self.stage(&arg);
                                let unique = if self.is_unique_local(name) {
                                    "_unique"
                                } else {
                                    ""
                                };
                                self.line(format!(
                                    "gc_concat_int_inplace{unique}(&{place}, {n});"
                                ));
                                return;
                            }
                        } else if Self::is_pure(rhs) {
                            let piece = self.stage(rhs);
                            let unique = if self.is_unique_local(name) {
                                "_unique"
                            } else {
                                ""
                            };
                            self.line(format!(
                                "gc_concat_inplace{unique}(&{place}, {piece});"
                            ));
                            return;
                        }
                    }
                }
                let value = match op {
                    None => self.expr(e),
                    Some(op) => {
                        let current = self.fresh();
                        self.line(format!("{} {current} = {place};", c_type(&ty)));
                        if op == "+" && ty == Type::Str {
                            if let Some(arg) =
                                self.str_int_arg(e).map(|a| a.clone())
                            {
                                let n = self.stage(&arg);
                                format!("gc_concat_int_fast({current}, {n})")
                            } else {
                                let rhs = self.stage(e);
                                self.apply_op(op, &current, &rhs, &ty, pos)
                            }
                        } else {
                            let rhs = self.stage(e);
                            self.apply_op_lit(op, &current, &rhs, &ty, pos, const_int(e))
                        }
                    }
                };
                self.line(format!("{place} = {value};"));
            }
            ExprKind::Field(object, field) => {
                let record = match self.ty(object) {
                    Type::Record(name) => name.clone(),
                    _ => unreachable!("checked field target"),
                };
                let (index, _) = self.field_index(&record, field);
                let object = self.stage(object);
                let place = format!("{object}[{index}].{}", slot_member(&ty));
                let value = match op {
                    None => self.expr(e),
                    Some(op) => {
                        let current = self.fresh();
                        self.line(format!("{} {current} = {place};", c_type(&ty)));
                        if op == "+" && ty == Type::Str {
                            if let Some(arg) =
                                self.str_int_arg(e).map(|a| a.clone())
                            {
                                let n = self.stage(&arg);
                                format!("gc_concat_int_fast({current}, {n})")
                            } else {
                                let rhs = self.stage(e);
                                self.apply_op(op, &current, &rhs, &ty, pos)
                            }
                        } else {
                            let rhs = self.stage(e);
                            self.apply_op_lit(op, &current, &rhs, &ty, pos, const_int(e))
                        }
                    }
                };
                self.line(format!("{place} = {value};"));
            }
            ExprKind::Index(container, key) => {
                // Checked: only map entries are assignable through [].
                if let Some((part, arg, int_first)) = self
                    .concat_int_key(key)
                    .map(|(p, a, f)| (p.clone(), a.clone(), f))
                {
                    let map = self.stage(container);
                    let (part, n) =
                        self.stage_concat_int_key(&part, &arg, int_first);
                    let first = if int_first { 1 } else { 0 };
                    let value = match op {
                        None => self.stage(e),
                        Some(op) => {
                            let current = self.fresh();
                            self.line(format!(
                                "{} {current} = gc_map_get_concat_int({map}, {part}, {n}, {first}, {pos}).{};",
                                c_type(&ty),
                                slot_member(&ty)
                            ));
                            let combined = if op == "+" && ty == Type::Str {
                                if let Some(arg) =
                                    self.str_int_arg(e).map(|a| a.clone())
                                {
                                    let n = self.stage(&arg);
                                    format!(
                                        "gc_concat_int_fast({current}, {n})"
                                    )
                                } else {
                                    let rhs = self.stage(e);
                                    self.apply_op(op, &current, &rhs, &ty, pos)
                                }
                            } else {
                                let rhs = self.stage(e);
                                self.apply_op_lit(
                                    op,
                                    &current,
                                    &rhs,
                                    &ty,
                                    pos,
                                    const_int(e),
                                )
                            };
                            let staged = self.fresh();
                            self.line(format!(
                                "{} {staged} = {combined};",
                                c_type(&ty)
                            ));
                            staged
                        }
                    };
                    let slot = self.fresh();
                    self.line(format!("gc_slot {slot};"));
                    self.line(format!(
                        "{slot}.{} = {value};",
                        slot_member(&ty)
                    ));
                    self.line(format!(
                        "gc_map_set_concat_int({map}, {part}, {n}, {first}, {slot});"
                    ));
                    return;
                }
                let map = self.stage(container);
                let key = self.stage(key);
                let value = match op {
                    None => self.stage(e),
                    Some(op) => {
                        let current = self.fresh();
                        self.line(format!(
                            "{} {current} = gc_map_get({map}, {key}, {pos}).{};",
                            c_type(&ty),
                            slot_member(&ty)
                        ));
                        let combined = if op == "+" && ty == Type::Str {
                            if let Some(arg) =
                                self.str_int_arg(e).map(|a| a.clone())
                            {
                                let n = self.stage(&arg);
                                format!("gc_concat_int_fast({current}, {n})")
                            } else {
                                let rhs = self.stage(e);
                                self.apply_op(op, &current, &rhs, &ty, pos)
                            }
                        } else {
                            let rhs = self.stage(e);
                            self.apply_op_lit(op, &current, &rhs, &ty, pos, const_int(e))
                        };
                        let staged = self.fresh();
                        self.line(format!("{} {staged} = {combined};", c_type(&ty)));
                        staged
                    }
                };
                let slot = self.fresh();
                self.line(format!("gc_slot {slot};"));
                self.line(format!("{slot}.{} = {value};", slot_member(&ty)));
                self.line(format!("gc_map_set({map}, {key}, {slot});"));
            }
            _ => unreachable!("checked assignment target"),
        }
    }

    // C does not order argument or operand evaluation. Finish each operand
    // in a separate statement before starting the next one.
    fn stage(&mut self, e: &Expr) -> String {
        let value = self.expr(e);
        let tmp = self.fresh();
        // A void expression (channel[void] send argument, a void
        // call) already emitted its effect; stage a dummy int.
        let ty = if *self.ty(e) == Type::Void {
            "gc_int"
        } else {
            c_type(self.ty(e))
        };
        self.line(format!("{ty} {tmp} = {value};"));
        tmp
    }

    fn wrap_optional(&mut self, value: String, inner: &Type) -> String {
        let tmp = self.fresh();
        self.line(format!("{} {tmp} = {value};", c_type(inner)));
        format!("gc_opt_some(&{tmp}, {}, {})", tag_of(inner), aux_of(inner))
    }

    fn value_to_str(&mut self, ty: &Type, value: String) -> String {
        match ty {
            Type::Ptr(_) => format!("gc_from_ptr({value})"),
            Type::Int => format!("gc_from_int({value})"),
            Type::Float => format!("gc_from_float({value})"),
            Type::Bool => format!("gc_from_bool({value})"),
            Type::Str | Type::Bytes => value,
            Type::Array(_) => format!("gc_arr_str({value})"),
            Type::Map(_) => format!("gc_map_str({value})"),
            Type::Record(name)
                if name.starts_with("Future[") || name.starts_with("Channel[") =>
            {
                "gc_string(\"record\", 6)".into()
            }
            Type::Record(name) => format!("gw_rec_str_{}({value})", symbol("", name)),
            Type::Enum(name) => {
                let variants = self.enums[name.as_str()].variants.iter()
                    .map(|v| { let text = format!("{name}.{v}"); format!("{{{}, {}, 0, {}}}", quoted(&text), text.len(), text.chars().count()) })
                    .collect::<Vec<_>>().join(", ");
                let tmp = self.fresh();
                self.line(format!("static gc_str {tmp}[] = {{{variants}}};"));
                format!("gc_enum_str({value}, {tmp}, {})", self.enums[name.as_str()].variants.len())
            }
            Type::Optional(inner) => {
                if let Type::Enum(name) = &**inner {
                    let variants = self.enums[name.as_str()].variants.iter()
                        .map(|v| { let text = format!("{name}.{v}"); format!("{{{}, {}, 0, {}}}", quoted(&text), text.len(), text.chars().count()) })
                        .collect::<Vec<_>>().join(", ");
                    let tmp = self.fresh();
                    self.line(format!("static gc_str {tmp}[] = {{{variants}}};"));
                    return format!("gc_opt_enum_str({value}, {tmp}, {})", self.enums[name.as_str()].variants.len());
                }
                format!("gc_opt_str({value}, {}, {})", channel_tag(inner), aux_of(inner))
            }
            Type::Result(ok, err) => format!(
                "gc_result_str({value}, {}, {}, {}, {})",
                tag_of(ok), aux_of(ok), tag_of(err), aux_of(err)
            ),
            Type::Tuple(items) => {
                let parts: Vec<String> = items.iter().enumerate().map(|(i, item)| {
                    format!("gc_slot_str({value}[{i}], {}, {})", tag_of(item), aux_of(item))
                }).collect();
                let mut out = format!("gc_string({}, 1)", quoted("("));
                for (i, part) in parts.into_iter().enumerate() {
                    if i > 0 { out = format!("gc_concat({out}, gc_string({}, 2))", quoted(", ")); }
                    out = format!("gc_concat({out}, {part})");
                }
                format!("gc_concat({out}, gc_string({}, 1))", quoted(")"))
            }
            Type::Func(..) => format!("gc_string({}, 4)", quoted("<fn>")),
            Type::Void => unreachable!("void to str"),
        }
    }

    // Emit prerequisites and return a C expression to be consumed once.
    fn expr(&mut self, e: &Expr) -> String {
        if let Some(value) = self.chain_values.get(&e.pos) {
            return value.clone();
        }
        if self.chain_level {
            self.chain_level = false;
            return self.expr_wrapped(e);
        }
        if let Some((levels, operands)) = coalesce_chain(e) {
            if levels.len() >= CHAIN_FOLD_MIN {
                return self.expr_coalesce_chain(&levels, &operands);
            }
        }
        let (levels, bottom) = chain_spine(e);
        if levels.len() < CHAIN_FOLD_MIN {
            return self.expr_wrapped(e);
        }
        // Long flat chain: emit the bottom operand, then each
        // level with the ordinary one-level arm, staging the
        // recorded left value instead of recursing into it.
        // Statement order and temp numbering match the
        // recursive walk, and the C stays flat because every
        // level stages its left operand into a temp.
        let enum_bottom = matches!(
            (&levels[0].kind, &bottom.kind),
            (ExprKind::Field(_, _), ExprKind::Var(name))
                if self.enums.contains_key(name.as_str())
        );
        let mut value = if enum_bottom {
            // The field arm returns the variant index without
            // staging the enum name.
            String::from("0")
        } else {
            self.expr(bottom)
        };
        self.chain_values.insert(bottom.pos, value.clone());
        for level in &levels {
            self.chain_level = true;
            value = self.expr(level);
            self.chain_level = false;
            self.chain_values.insert(level.pos, value.clone());
        }
        self.chain_values.remove(&bottom.pos);
        for level in &levels {
            self.chain_values.remove(&level.pos);
        }
        value
    }

    // A long ?? chain emitted flat: one result temp, one done
    // flag, and a sequential block per operand, so neither
    // this walk nor the C nesting grows with the chain.
    fn expr_coalesce_chain(
        &mut self,
        levels: &[&Expr],
        operands: &[&Expr],
    ) -> String {
        let result_ty = self.ty(levels[levels.len() - 1]).clone();
        let result = self.fresh();
        self.line(format!("{} {result};", c_type(&result_ty)));
        let done = self.fresh();
        self.line(format!("gc_bool {done} = 0;"));
        for (index, operand) in operands[..operands.len() - 1].iter().enumerate() {
            let inner = match self.ty(operand) {
                Type::Optional(inner) => (**inner).clone(),
                _ => unreachable!("checked coalesce operand"),
            };
            let guarded = index > 0;
            if guarded {
                self.open(format!("if (!{done})"));
            }
            let staged = self.stage(operand);
            self.open(format!("if ({staged}.len > 0)"));
            let extracted = if inner == Type::Int {
                format!("gc_get_int({staged}, 0)")
            } else {
                format!("(({} *){staged}.data)[0]", c_type(&inner))
            };
            let value = if matches!(result_ty, Type::Optional(_)) {
                self.wrap_optional(extracted, &inner)
            } else {
                extracted
            };
            self.line(format!("{result} = {value};"));
            self.line(format!("{done} = 1;"));
            self.close();
            if guarded {
                self.close();
            }
        }
        self.open(format!("if (!{done})"));
        let fallback = self.expr(operands[operands.len() - 1]);
        self.line(format!("{result} = {fallback};"));
        self.close();
        result
    }

    fn expr_wrapped(&mut self, e: &Expr) -> String {
        if let Some((from, to)) = self
            .types
            .coerce
            .get(&(self.current_fn.clone(), e.pos))
            .cloned()
        {
            if let (Type::Record(from), Type::Record(to)) = (&from, &to) {
                if self.records.get(to.as_str()).is_some_and(|d| d.is_interface) {
                    let value = self.expr_raw(e);
                    let fat = self.fresh();
                    self.line(format!("gc_rec {fat} = gc_record(2);"));
                    self.line(format!("{fat}[0].r = {value};"));
                    self.line(format!(
                        "{fat}[1].p = (void *)gw_vt_{}_{};",
                        symbol("", from),
                        symbol("", to)
                    ));
                    return fat;
                }
            }
        }
        let ty = self.ty(e).clone();
        if self.types.coerced.contains(&(self.current_fn.clone(), e.pos)) {
            if let Type::Optional(inner) = &ty {
                let value = self.expr_raw(e);
                return self.wrap_optional(value, inner);
            }
        }
        match (&ty, &e.kind) {
            (Type::Optional(inner), ExprKind::NoneLit) => {
                format!("gc_opt_none({}, {})", tag_of(inner), aux_of(inner))
            }
            (Type::Optional(inner), ExprKind::Call(name, args))
                if name == "some"
                    && args.len() == 1
                    && !self.program.contains_key(name.as_str())
                    && !self.types.local_calls.contains_key(&(
                        self.current_fn.clone(),
                        e.pos,
                    )) =>
            {
                let value = self.stage(&args[0]);
                self.wrap_optional(value, inner)
            }
            (Type::Result(ok, _), ExprKind::Call(name, args))
                if name == "ok"
                    && !self.program.contains_key(name.as_str())
                    && !self.types.local_calls.contains_key(&(
                        self.current_fn.clone(),
                        e.pos,
                    )) =>
            {
                let value = self.stage(&args[0]);
                let tmp = self.fresh();
                self.line(format!("{} {tmp} = {value};", c_type(ok)));
                format!("gc_result_ok(&{tmp}, {}, {})", tag_of(ok), aux_of(ok))
            }
            (Type::Result(_, err), ExprKind::Call(name, args))
                if name == "err"
                    && !self.program.contains_key(name.as_str())
                    && !self.types.local_calls.contains_key(&(
                        self.current_fn.clone(),
                        e.pos,
                    )) =>
            {
                let value = self.stage(&args[0]);
                let tmp = self.fresh();
                self.line(format!("{} {tmp} = {value};", c_type(err)));
                format!("gc_result_err(&{tmp}, {}, {})", tag_of(err), aux_of(err))
            }
            _ => self.expr_raw(e),
        }
    }

    fn expr_raw(&mut self, e: &Expr) -> String {
        let pos = self.locations.packed(e.pos);
        match &e.kind {
            ExprKind::Int(i64::MIN) => String::from("(-9223372036854775807LL - 1LL)"),
            ExprKind::Int(n) => format!("{n}LL"),
            ExprKind::Float(v) => format!("{v:?}"),
            ExprKind::Bool(b) => u8::from(*b).to_string(),
            ExprKind::Str(s) => str_literal(s),
            ExprKind::Var(name) if name == "none" && matches!(self.ty(e), Type::Optional(_)) => {
                let inner = match self.ty(e) { Type::Optional(inner) => (**inner).clone(), _ => unreachable!() };
                format!("gc_opt_none({}, {})", tag_of(&inner), aux_of(&inner))
            }
            ExprKind::Var(name) => match self.types.consts.get(name) {
                // Consts inline as literals: no call, no storage.
                Some(ConstValue::Int(n)) if *n == i64::MIN => {
                    String::from("(-9223372036854775807LL - 1LL)")
                }
                Some(ConstValue::Int(n)) => format!("{n}LL"),
                Some(ConstValue::Float(v)) => format!("{v:?}"),
                Some(ConstValue::Bool(b)) => u8::from(*b).to_string(),
                Some(ConstValue::Str(text)) => str_literal(text),
                None => {
                    if (matches!(self.ty(e), Type::Func(..))
                        || matches!(
                            self.ty(e),
                            Type::Optional(inner)
                                if matches!(**inner, Type::Func(..))
                        ))
                        && self.program.contains_key(name.as_str())
                    {
                        // Closure value: slot 0 is the code pointer,
                        // later slots hold captured variable cells.
                        let captures = self
                            .types
                            .captures
                            .get(name.as_str())
                            .cloned()
                            .unwrap_or_default();
                        let closure = self.fresh();
                        self.line(format!(
                            "gc_rec {closure} = gc_record({});",
                            captures.len() + 1
                        ));
                        self.line(format!(
                            "{closure}[0].p = (void *){};",
                            symbol("gw_f_", name)
                        ));
                        for (index, (capture, _)) in captures.iter().enumerate() {
                            // The cell itself travels, so reads and
                            // writes are shared with the enclosing scope.
                            let cell = if self
                                .current_captures
                                .iter()
                                .any(|(n, _)| n == capture)
                            {
                                let outer = self
                                    .current_captures
                                    .iter()
                                    .position(|(n, _)| n == capture)
                                    .unwrap();
                                format!("((gc_rec)gw_env)[{}].r", outer + 1)
                            } else {
                                symbol("gw_c_", capture)
                            };
                            self.line(format!("{closure}[{}].r = {cell};", index + 1));
                        }
                        closure
                    } else {
                        let ty = self.ty(e).clone();
                        self.var_place(name, &ty)
                    }
                }
            },
            ExprKind::NoneLit => "gc_opt_none(GC_INT, 0)".into(),
            ExprKind::Tuple(items) => {
                let tys = match self.ty(e) { Type::Tuple(tys) => tys.clone(), _ => unreachable!() };
                let mut values = Vec::new();
                for item in items { values.push(self.stage(item)); }
                let tuple = self.fresh();
                self.line(format!("gc_rec {tuple} = gc_record({});", items.len()));
                for (i, (value, ty)) in values.into_iter().zip(&tys).enumerate() {
                    self.line(format!("{tuple}[{i}].{} = {value};", slot_member(ty)));
                }
                tuple
            }
            ExprKind::Template(parts) => {
                if parts.len() >= CHAIN_FOLD_MIN {
                    // Accumulate into a staged temporary, one
                    // line per part: nesting the concat calls
                    // copies the growing C text per part and
                    // nests the C expression just as deep.
                    let acc = self.fresh();
                    self.line(format!(
                        "gc_str {acc} = gc_string({}, 0);",
                        quoted("")
                    ));
                    for part in parts {
                        let ty = self.ty(part).clone();
                        let value = self.stage(part);
                        if ty == Type::Int {
                            self.line(format!(
                                "{acc} = gc_concat_int_fast({acc}, {value});"
                            ));
                        } else {
                            let text = self.value_to_str(&ty, value);
                            self.line(format!(
                                "{acc} = gc_concat_fast({acc}, {text});"
                            ));
                        }
                    }
                    return acc;
                }
                let mut out = format!("gc_string({}, 0)", quoted(""));
                for part in parts {
                    let ty = self.ty(part).clone();
                    let value = self.stage(part);
                    out = if ty == Type::Int {
                        format!("gc_concat_int_fast({out}, {value})")
                    } else {
                        let text = self.value_to_str(&ty, value);
                        format!("gc_concat_fast({out}, {text})")
                    };
                }
                out
            }
            ExprKind::Spread(inner) => self.expr(inner),
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => self.expr(inner),
            ExprKind::Await(inner) => {
                let future = self.stage(inner);
                let ty = self.ty(e).clone();
                let pos = self.locations.packed(e.pos);
                if ty == Type::Void {
                    self.line(format!("gc_await({future}, {pos});"));
                    "0".into()
                } else {
                    format!("gc_await({future}, {pos}).{}", slot_member(&ty))
                }
            }
            ExprKind::Try(inner) => {
                let value = self.stage(inner);
                let inner_ty = self.ty(inner).clone();
                let Type::Result(ok, err) = &inner_ty else { unreachable!() };
                let (ok, err) = ((**ok).clone(), (**err).clone());
                self.open(format!("if ({value}.len == 2)"));
                // Rebuild the error in the current function's result type.
                let err_value = if err == Type::Int {
                    format!("gc_get_int({value}, 0)")
                } else {
                    format!("(({0} *){value}.data)[0]", c_type(&err))
                };
                let tmp = self.fresh();
                self.line(format!("{} {tmp} = {err_value};", c_type(&err)));
                self.line(format!("return gc_result_err(&{tmp}, {}, {});", tag_of(&err), aux_of(&err)));
                self.close();
                if ok == Type::Int {
                    format!("gc_get_int({value}, 0)")
                } else {
                    format!("(({0} *){value}.data)[0]", c_type(&ok))
                }
            }
            ExprKind::Comprehension(projection, name, source, predicate) => {
                let element = element_type(self.ty(e)).clone();
                let result = self.fresh();
                self.line(format!("gc_arr {result} = gc_array(0, {});", tag_of(&element)));
                if matches!(element, Type::Record(_)) {
                    self.line(format!("{result}.aux = {};", aux_of(&element)));
                }
                self.open_for(name, source);
                if let Some(predicate) = predicate {
                    let test = self.expr(predicate);
                    self.line(format!("if (!({test})) continue;"));
                }
                let item = self.stage(projection);
                let elem = self.fresh();
                self.line(format!("{} {elem} = {item};", c_type(&element)));
                self.line(format!("{result} = gc_append({result}, &{elem}, {});", tag_of(&element)));
                self.close();
                result
            }
            ExprKind::Array(items) if items.iter().any(|i| matches!(i.kind, ExprKind::Spread(_))) => {
                let element = element_type(self.ty(e)).clone();
                let array = self.fresh();
                self.line(format!("gc_arr {array} = gc_array(0, {});", tag_of(&element)));
                if matches!(element, Type::Record(_)) {
                    self.line(format!("{array}.aux = {};", aux_of(&element)));
                }
                for item in items {
                    if let ExprKind::Spread(inner) = &item.kind {
                        let value = self.stage(inner);
                        self.line(format!("{array} = gc_concat_arr({array}, {value});"));
                    } else {
                        let value = self.stage(item);
                        let elem = self.fresh();
                        self.line(format!("{} {elem} = {value};", c_type(&element)));
                        self.line(format!("{array} = gc_append({array}, &{elem}, {});", tag_of(&element)));
                    }
                }
                array
            }
            ExprKind::Array(items) => {
                let element = element_type(self.ty(e)).clone();
                let element = &element;
                let tag = tag_of(element);
                let ty = c_type(element);
                let array = self.fresh();
                let n = items.len();
                let constants: Option<Vec<String>> =
                    items.iter().map(|item| const_element(item, element)).collect();
                // Empty arrays take the allocating path so record
                // element descriptors (aux) are set for later appends.
                if let Some(constants) = constants.filter(|_| !items.is_empty()) {
                    // Arrays are immutable and literal elements have no side
                    // effects, so one static copy can serve every evaluation
                    // instead of allocating in the arena each time.
                    self.line(format!(
                        "static {ty} {array}_data[] = {{{}}};",
                        constants.join(", ")
                    ));
                    self.line(format!("gc_arr {array} = {{{array}_data, {n}, 0, 0, {tag}, 0}};"));
                } else {
                    self.line(format!("gc_arr {array} = gc_array({n}, {tag});"));
                    if matches!(element, Type::Record(_)) {
                        self.line(format!("{array}.aux = {};", aux_of(element)));
                    }
                    for (i, item) in items.iter().enumerate() {
                        let value = self.expr(item);
                        self.line(format!("(({ty} *){array}.data)[{i}] = {value};"));
                    }
                }
                array
            }
            ExprKind::Index(container, index) => {
                let container_ty = self.ty(container).clone();
                if let Type::Map(value) = &container_ty {
                    if let Some((part, arg, int_first)) = self
                        .concat_int_key(index)
                        .map(|(p, a, f)| (p.clone(), a.clone(), f))
                    {
                        let member = slot_member(value);
                        let container = self.stage(container);
                        let (part, n) = self
                            .stage_concat_int_key(&part, &arg, int_first);
                        let first = if int_first { 1 } else { 0 };
                        return format!(
                            "gc_map_get_concat_int({container}, {part}, {n}, {first}, {pos}).{member}"
                        );
                    }
                }
                let tuple_index = match &index.kind { ExprKind::Int(n) => *n, _ => 0 };
                let container = self.stage(container);
                let index = self.stage(index);
                // Element type comes from the container, not ty(e):
                // in a coercion context (return xs[0] as str?) the
                // expression type is the wrapper, and casting the
                // element pointer to the wrapper type broke the C.
                match container_ty {
                    Type::Tuple(items) => {
                        let _ = index;
                        let item = items.get(tuple_index as usize)
                            .cloned().unwrap_or(Type::Int);
                        format!("{container}[{tuple_index}].{}", slot_member(&item))
                    }
                    Type::Str => format!("gc_char_at({container}, {index}, {pos})"),
                    Type::Bytes => format!("gc_byte_at({container}, {index}, {pos})"),
                    Type::Map(value) => format!(
                        "gc_map_get({container}, {index}, {pos}).{}",
                        slot_member(&value)
                    ),
                    Type::Array(item) => {
                        if *item == Type::Int {
                            format!("gc_index_int({container}, {index}, {pos})")
                        } else {
                            let ty = c_type(&item);
                            format!("*({ty} *)gc_index({container}, {index}, {pos})")
                        }
                    }
                    _ => {
                        let ty = c_type(self.ty(e));
                        if self.ty(e) == &Type::Int {
                            format!("gc_index_int({container}, {index}, {pos})")
                        } else {
                            format!("*({ty} *)gc_index({container}, {index}, {pos})")
                        }
                    }
                }
            }
            ExprKind::Field(object, field) => {
                if let Type::Enum(name) = self.ty(object) {
                    let index = self.enums[name.as_str()].variants.iter().position(|v| v == field).unwrap();
                    return format!("{index}LL");
                }
                let record = match self.ty(object) {
                    Type::Record(name) => name.clone(),
                    _ => unreachable!("checked field access"),
                };
                let (index, _) = self.field_index(&record, field);
                let object = self.stage(object);
                format!("{object}[{index}].{}", slot_member(self.ty(e)))
            }
            ExprKind::OptField(object, field) => {
                let object_ty = self.ty(object).clone();
                let Type::Optional(inner) = &object_ty else { unreachable!() };
                let Type::Record(record) = &**inner else { unreachable!() };
                let (index, field_ty) = self.field_index(record, field);
                let value = self.stage(object);
                format!("gc_opt_field({value}, {index}, {}, {})", tag_of(&field_ty), aux_of(&field_ty))
            }
            ExprKind::Slice(container, start, end) => {
                let container_ty = self.ty(container).clone();
                let value = self.stage(container);
                let start_value = match start {
                    Some(start) => self.stage(start),
                    None => "0".into(),
                };
                let end_value = match end {
                    Some(end) => self.stage(end),
                    None => match container_ty {
                        Type::Str => format!("gc_strlen({value})"),
                        _ => format!("{value}.len"),
                    },
                };
                match container_ty {
                    Type::Str => format!("gc_slice_str({value}, {start_value}, {end_value})"),
                    Type::Bytes => format!("gc_slice_bytes({value}, {start_value}, {end_value}, {pos})"),
                    _ => format!("gc_slice_arr({value}, {start_value}, {end_value}, {pos})"),
                }
            }
            ExprKind::CallExpr(callee, args) => {
                let callee_ty = self.ty(callee).clone();
                let Type::Func(params, ret) = &callee_ty else { unreachable!() };
                let fn_value = self.stage(callee);
                let mut values = Vec::new();
                for arg in args { values.push(self.stage(arg)); }
                let mut param_types = vec!["void *".to_string()];
                let mut call_values = vec![fn_value.clone()];
                if let Some(depth) = self.depth_arg() {
                    param_types.push("gc_int".to_string());
                    call_values.push(depth);
                }
                param_types.extend(params.iter().map(|t| c_type(t).to_string()));
                let param_types = param_types.join(", ");
                call_values.extend(values);
                self.enter(pos);
                let call = format!("(({} (*)({})) {fn_value}[0].p)({})", c_type(ret), param_types, call_values.join(", "));
                if **ret == Type::Void {
                    self.line(format!("{call};"));
                    self.leave();
                    "0".into()
                } else {
                    let result = self.fresh();
                    self.line(format!("{} {result} = {call};", c_type(ret)));
                    self.leave();
                    result
                }
            }
            ExprKind::MethodCall(object, method, args, optional) => {
                let object_ty = self.ty(object).clone();
                let record = match &object_ty {
                    Type::Record(name) => name.clone(),
                    Type::Optional(inner) => match &**inner {
                        Type::Record(name) => name.clone(),
                        _ => unreachable!(),
                    },
                    _ => unreachable!(),
                };
                if *optional
                    && (record.starts_with("Future[")
                        || record.starts_with("Channel["))
                {
                    // ?. on an optional channel/future: none
                    // short-circuits to none (arguments stay
                    // unevaluated, like an optional record);
                    // a present container runs the plain method
                    // and wraps its result, flattening an
                    // already-optional one (try_recv and
                    // recv_timeout, recv of an optional element).
                    // send/close never reach here: the checker
                    // rejects a void optional method call.
                    let value = self.stage(object);
                    let inner = match self.ty(e) {
                        Type::Optional(inner) => (**inner).clone(),
                        _ => unreachable!(),
                    };
                    let elem0 = split_mangled(&record)
                        .map(|(_, args)| args[0].clone())
                        .unwrap_or_else(|| inner.clone());
                    if method == "recv"
                        && matches!(elem0, Type::Optional(_))
                    {
                        // Flattened result, no argument: a plain
                        // ternary, no result block.
                        let receiver = self.fresh();
                        self.line(format!(
                            "gc_rec {receiver} = {value}.len > 0 ? ((gc_rec *){value}.data)[0] : 0;"
                        ));
                        let pos = self.locations.packed(e.pos);
                        return format!(
                            "({value}.len > 0 ? gc_channel_recv({receiver}, {pos}).a : gc_opt_none({}, {}))",
                            tag_of(&inner),
                            aux_of(&inner)
                        );
                    }
                    let result = self.fresh();
                    self.line(format!(
                        "gc_arr {result} = gc_opt_none({}, {});",
                        tag_of(&inner),
                        aux_of(&inner)
                    ));
                    self.open(format!("if ({value}.len > 0)"));
                    let receiver = self.fresh();
                    self.line(format!(
                        "gc_rec {receiver} = ((gc_rec *){value}.data)[0];"
                    ));
                    let pos = self.locations.packed(e.pos);
                    // The element type, distinct from `inner`
                    // when the result flattened (recv/try_recv
                    // of an optional element: the result is the
                    // element type itself).
                    let elem = split_mangled(&record)
                        .map(|(_, args)| args[0].clone())
                        .unwrap_or_else(|| inner.clone());
                    let (raw, raw_optional) =
                        if record.starts_with("Future[") {
                            match method.as_str() {
                                "ready" => (
                                    format!("gc_future_ready({receiver})"),
                                    false,
                                ),
                                _ => {
                                    let timeout = self.stage(&args[0]);
                                    (
                                        format!(
                                            "gc_future_wait({receiver}, {timeout})"
                                        ),
                                        false,
                                    )
                                }
                            }
                        } else {
                            match method.as_str() {
                                "len" => (
                                    format!("gc_channel_len({receiver})"),
                                    false,
                                ),
                                "recv" => (
                                    format!(
                                        "gc_channel_recv({receiver}, {pos}).{}",
                                        slot_member(&elem)
                                    ),
                                    matches!(elem, Type::Optional(_)),
                                ),
                                "try_recv" | "recv_timeout" => {
                                    let slot = self.fresh();
                                    let got = self.fresh();
                                    self.line(format!("gc_slot {slot};"));
                                    if method == "try_recv" {
                                        self.line(format!(
                                            "gc_bool {got} = gc_channel_try_recv({receiver}, &{slot});"
                                        ));
                                    } else {
                                        let timeout =
                                            self.stage(&args[0]);
                                        let state = self.fresh();
                                        self.line(format!(
                                            "gc_int {state} = gc_channel_recv_timeout({receiver}, {timeout}, &{slot});"
                                        ));
                                        self.line(format!(
                                            "if ({state} < 0) {{ gc_slot gw_err; gw_err.s = gc_string(\"recv on closed channel\", 22); gc_throw(gw_err, GC_STR, 0, {pos}); }}"
                                        ));
                                        self.line(format!(
                                            "gc_bool {got} = {state} == 1;"
                                        ));
                                    }
                                    let item_value = self.fresh();
                                    self.line(format!(
                                        "{} {item_value} = {slot}.{};",
                                        c_type(&elem),
                                        channel_member(&elem)
                                    ));
                                    if matches!(elem, Type::Optional(_)) {
                                        // Flatten: empty/timeout and
                                        // a sent none are both none.
                                        (
                                            format!(
                                                "({got} ? {item_value} : gc_opt_none({}, {}))",
                                                tag_of(&inner),
                                                aux_of(&inner)
                                            ),
                                            true,
                                        )
                                    } else {
                                        (
                                            format!(
                                                "({got} ? gc_opt_some(&{item_value}, {}, {}) : gc_opt_none({}, {}))",
                                                channel_tag(&elem),
                                                aux_of(&elem),
                                                channel_tag(&elem),
                                                aux_of(&elem)
                                            ),
                                            true,
                                        )
                                    }
                                }
                                _ => unreachable!(),
                            }
                        };
                    let wrapped = if raw_optional {
                        raw
                    } else {
                        self.wrap_optional(raw, &inner)
                    };
                    self.line(format!("{result} = {wrapped};"));
                    self.close();
                    return result;
                }
                if record.starts_with("Future[") {
                    let future = self.stage(object);
                    return match method.as_str() {
                        "ready" => format!("gc_future_ready({future})"),
                        _ => {
                            let timeout = self.stage(&args[0]);
                            format!("gc_future_wait({future}, {timeout})")
                        }
                    };
                }
                if record.starts_with("Channel[") {
                    let channel = self.stage(object);
                    let pos = self.locations.packed(e.pos);
                    return match method.as_str() {
                        "send" => {
                            let ty = self.ty(&args[0]).clone();
                            let value = self.stage(&args[0]);
                            let slot = self.fresh();
                            self.line(format!("gc_slot {slot};"));
                            self.line(format!(
                                "{slot}.{} = {};",
                                channel_member(&ty),
                                if ty == Type::Void { "0" } else { &value }
                            ));
                            self.line(format!(
                                "gc_channel_send({channel}, {slot});"
                            ));
                            "0".into()
                        }
                        "recv" => {
                            let ty = self.ty(e).clone();
                            if ty == Type::Void {
                                self.line(format!(
                                    "gc_channel_recv({channel}, {pos});"
                                ));
                                "0".into()
                            } else {
                                format!(
                                    "gc_channel_recv({channel}, {pos}).{}",
                                    slot_member(&ty)
                                )
                            }
                        }
                        "try_recv" | "recv_timeout" => {
                            // Optional[T]: none on empty/timeout,
                            // some(value) otherwise; a closed,
                            // drained channel throws like recv.
                            let item = match self.ty(e).clone() {
                                Type::Optional(inner) => *inner,
                                _ => unreachable!(),
                            };
                            let slot = self.fresh();
                            let got = self.fresh();
                            self.line(format!("gc_slot {slot};"));
                            if method == "try_recv" {
                                self.line(format!(
                                    "gc_bool {got} = gc_channel_try_recv({channel}, &{slot});"
                                ));
                            } else {
                                let timeout = self.stage(&args[0]);
                                let state = self.fresh();
                                self.line(format!(
                                    "gc_int {state} = gc_channel_recv_timeout({channel}, {timeout}, &{slot});"
                                ));
                                self.line(format!(
                                    "if ({state} < 0) {{ gc_slot gw_err; gw_err.s = gc_string(\"recv on closed channel\", 22); gc_throw(gw_err, GC_STR, 0, {pos}); }}"
                                ));
                                self.line(format!("gc_bool {got} = {state} == 1;"));
                            }
                            let value = self.fresh();
                            self.line(format!(
                                "{} {value} = {slot}.{};",
                                if item == Type::Void {
                                    "gc_int"
                                } else {
                                    c_type(&item)
                                },
                                channel_member(&item)
                            ));
                            format!(
                                "({got} ? gc_opt_some(&{value}, {}, {}) : gc_opt_none({}, {}))",
                                channel_tag(&item),
                                aux_of(&item),
                                channel_tag(&item),
                                aux_of(&item)
                            )
                        }
                        "len" => format!("gc_channel_len({channel})"),
                        _ => {
                            self.line(format!("gc_channel_close({channel});"));
                            "0".into()
                        }
                    };
                }
                let full = format!("{record}.{method}");
                let decl = self.records[record.as_str()];
                if decl.is_interface && !*optional {
                    let index = decl.methods.iter().position(|m| m == method).unwrap();
                    let fat = self.stage(object);
                    let signature = self.types.signatures[&full].clone();
                    let ret = self.types.ret[&full].clone();
                    let table = format!("((void **){fat}[1].p)");
                    let receiver = format!("{fat}[0].r");
                    return self.dispatch_call(
                        &table,
                        index,
                        receiver,
                        &signature[1..],
                        &ret,
                        args,
                        pos,
                    );
                }
                if self.in_hierarchy(&record) && !*optional {
                    if let Some(index) = decl.methods.iter().position(|m| m == method) {
                        let receiver = self.stage(object);
                        let signature = self.types.signatures[&full].clone();
                        let ret = self.types.ret[&full].clone();
                        let table = format!("((void **){receiver}[0].p)");
                        return self.dispatch_call(
                            &table,
                            index,
                            receiver,
                            &signature[1..],
                            &ret,
                            args,
                            pos,
                        );
                    }
                }
                if *optional {
                    let value = self.stage(object);
                    let ret = self.types.ret[&full].clone();
                    let result = self.fresh();
                    let inner = match self.ty(e) { Type::Optional(inner) => (**inner).clone(), _ => unreachable!() };
                    self.line(format!("gc_arr {result} = gc_opt_none({}, {});", tag_of(&inner), aux_of(&inner)));
                    self.open(format!("if ({value}.len > 0)"));
                    let receiver = self.fresh();
                    self.line(format!("gc_rec {receiver} = ((gc_rec *){value}.data)[0];"));
                    let call = self.call_user(&full, args, Some(receiver), pos);
                    let wrapped = self.wrap_optional(call, &ret);
                    self.line(format!("{result} = {wrapped};"));
                    self.close();
                    result
                } else {
                    let receiver = self.stage(object);
                    self.call_user(&full, args, Some(receiver), pos)
                }
            }
            ExprKind::Record(name, fields) => {
                // Evaluate fields in written order, store by declared index.
                let mut values = Vec::new();
                for (field, value) in fields {
                    let (index, ty) = self.field_index(name, field);
                    let ty = ty.clone();
                    values.push((index, ty, self.stage(value)));
                }
                // Fill omitted fields from defaults (literal/const).
                let decl = self.records[name.as_str()];
                for (index, (field, _)) in decl.fields.iter().enumerate() {
                    let index = index + self.field_offset(name);
                    if !values.iter().any(|(i, _, _)| *i == index) {
                        if let Some(default) = decl.defaults.get(index).and_then(|d| d.as_ref()) {
                            let (_, ty) = self.field_index(name, field);
                            let value = self.stage(default);
                            values.push((index, ty, value));
                        }
                    }
                }
                let record = self.fresh();
                let count =
                    self.records[name.as_str()].fields.len() + self.field_offset(name);
                self.line(format!("gc_rec {record} = gc_record({count});"));
                if self.in_hierarchy(name) {
                    self.line(format!(
                        "{record}[0].p = (void *)gw_vt_{};",
                        symbol("", name)
                    ));
                }
                for (index, ty, value) in values {
                    self.line(format!(
                        "{record}[{index}].{} = {value};",
                        slot_member(&ty)
                    ));
                }
                record
            }
            ExprKind::Map(entries) => {
                let value_ty = match self.ty(e) {
                    Type::Map(value) => (**value).clone(),
                    _ => unreachable!("checked map literal"),
                };
                let map = self.fresh();
                self.line(format!(
                    "gc_map *{map} = gc_map_new({}, {});",
                    tag_of(&value_ty),
                    aux_of(&value_ty)
                ));
                for (key, value) in entries {
                    let key = self.stage(key);
                    let value = self.stage(value);
                    let slot = self.fresh();
                    self.line(format!("gc_slot {slot};"));
                    self.line(format!("{slot}.{} = {value};", slot_member(&value_ty)));
                    self.line(format!("gc_map_set({map}, {key}, {slot});"));
                }
                map
            }
            ExprKind::Unary(op, operand) => {
                let value = self.stage(operand);
                match op.as_str() {
                    "-" if self.ty(e) == &Type::Float => format!("(-{value})"),
                    "-" => format!("gc_neg_fast({value}, {pos})"),
                    "~" => format!("~{value}"),
                    "!" => format!("!{value}"),
                    _ => unreachable!("unknown unary operator"),
                }
            }
            ExprKind::Binary(op, left, right) => self.binary(op, left, right, pos),
            ExprKind::Choose(cond, yes, no) => {
                let test = self.expr(cond);
                let result = self.fresh();
                let ty = c_type(self.ty(e));
                self.line(format!("{ty} {result};"));
                // Keep each branch's prerequisites inside its own C block.
                self.open(format!("if ({test})"));
                let value = self.expr(yes);
                self.line(format!("{result} = {value};"));
                self.close();
                self.open("else");
                let value = self.expr(no);
                self.line(format!("{result} = {value};"));
                self.close();
                result
            }
            ExprKind::Reduce(op, projection, name, source, predicate) => {
                self.reduce(op, projection, name, source, predicate.as_deref(), pos)
            }
            ExprKind::Call(name, args) => self.call(name, args, pos, e.pos),
        }
    }

    fn reduce(
        &mut self,
        op: &str,
        projection: &Expr,
        name: &str,
        source: &Expr,
        predicate: Option<&Expr>,
        pos: u64,
    ) -> String {
        let total = self.fresh();
        let float = self.ty(projection) == &Type::Float;
        if float {
            self.line(format!("gc_float {total} = 0.0;"));
        } else {
            self.line(format!("gc_int {total} = 0;"));
        }
        let found = match op {
            "sum" => None,
            "min" | "max" => {
                let flag = self.fresh();
                self.line(format!("gc_bool {flag} = 0;"));
                Some(flag)
            }
            _ => unreachable!("unknown reduction"),
        };

        self.open_for(name, source);
        if let Some(predicate) = predicate {
            let test = self.expr(predicate);
            self.line(format!("if (!({test})) continue;"));
        }
        let item = self.stage(projection);
        if let Some(flag) = &found {
            let pick = if float {
                format!("gc_{op}_float({total}, {item})")
            } else {
                format!("gc_{op}({total}, {item})")
            };
            self.line(format!("{total} = {flag} ? {pick} : {item};"));
            self.line(format!("{flag} = 1;"));
        } else if float {
            self.line(format!("{total} = {total} + {item};"));
        } else {
            self.line(format!("{total} = gc_add_fast({total}, {item}, {pos});"));
        }
        self.close();
        if let Some(flag) = found {
            self.line(format!("if (!{flag}) gc_empty({pos});"));
        }
        total
    }

    fn binary(&mut self, op: &str, left: &Expr, right: &Expr, pos: u64) -> String {
        if op == "??" {
            let a = self.stage(left);
            let result_ty = self.ty(right).clone();
            let result = self.fresh();
            self.line(format!("{} {result};", c_type(&result_ty)));
            self.open(format!("if ({a}.len > 0)"));
            let inner = match self.ty(left) { Type::Optional(inner) => (**inner).clone(), _ => unreachable!() };
            let value = if inner == Type::Int {
                format!("gc_get_int({a}, 0)")
            } else {
                format!("(({0} *){a}.data)[0]", c_type(&inner))
            };
            if matches!(result_ty, Type::Optional(_)) {
                let wrapped = self.wrap_optional(value, &inner);
                self.line(format!("{result} = {wrapped};"));
            } else {
                self.line(format!("{result} = {value};"));
            }
            self.close();
            self.open("else");
            let fallback = self.expr(right);
            self.line(format!("{result} = {fallback};"));
            self.close();
            return result;
        }
        if op == "in" {
            if matches!(self.ty(right), Type::Map(_)) {
                if let Some((part, arg, int_first)) = self
                    .concat_int_key(left)
                    .map(|(p, a, f)| (p.clone(), a.clone(), f))
                {
                    let (part, n) =
                        self.stage_concat_int_key(&part, &arg, int_first);
                    let b = self.stage(right);
                    let first = if int_first { 1 } else { 0 };
                    return format!(
                        "gc_map_has_concat_int({b}, {part}, {n}, {first})"
                    );
                }
            }
            let a = self.stage(left);
            let b = self.stage(right);
            return match self.ty(right) {
                Type::Str => format!("gc_contains({b}, {a})"),
                Type::Map(_) => format!("gc_map_has({b}, {a})"),
                Type::Array(item) => {
                    let slot = self.fresh();
                    self.line(format!("gc_slot {slot};"));
                    self.line(format!("{slot}.{} = {a};", slot_member(item)));
                    format!("gc_arr_contains({b}, {slot}, {})", tag_of(item))
                }
                _ => unreachable!("checked in"),
            };
        }
        if op == "+" && self.ty(left) == &Type::Str {
            if let Some(arg) = self.str_int_arg(right).map(|a| a.clone()) {
                let a = self.stage(left);
                let n = self.stage(&arg);
                return format!("gc_concat_int_fast({a}, {n})");
            }
        }
        if op == "+" && self.ty(right) == &Type::Str {
            if let Some(arg) = self.str_int_arg(left).map(|a| a.clone()) {
                let n = self.stage(&arg);
                let b = self.stage(right);
                return format!("gc_int_concat_fast({n}, {b})");
            }
        }
        let a = self.stage(left);
        if matches!(op, "&&" | "||") {
            let invert = if op == "||" { "!" } else { "" };
            self.open(format!("if ({invert}{a})"));
            let b = self.expr(right);
            self.line(format!("{a} = {b};"));
            self.close();
            return a;
        }
        let b = self.stage(right);
        let ty = self.ty(left).clone();
        self.apply_op_lit(op, &a, &b, &ty, pos, const_int(right))
    }

    // Both operands are already staged C values of the same checked type
    // (for comparisons, the operand type).
    fn apply_op(&mut self, op: &str, a: &str, b: &str, ty: &Type, pos: u64) -> String {
        self.apply_op_lit(op, a, b, ty, pos, None)
    }

    // lit is the right operand's value when it is an int literal:
    // a +/- literal then needs one overflow compare, not two.
    fn apply_op_lit(&mut self, op: &str, a: &str, b: &str, ty: &Type, pos: u64, lit: Option<i64>) -> String {
        match op {
            "+" if matches!(ty, Type::Str | Type::Bytes) => {
                format!("gc_concat_fast({a}, {b})")
            }
            "+" if matches!(ty, Type::Array(_)) => format!("gc_concat_arr({a}, {b})"),
            "==" | "!=" => {
                let equal = match ty {
                    Type::Str | Type::Bytes => format!("gc_eq({a}, {b})"),
                    Type::Record(name)
                        if name.starts_with("Future[")
                            || name.starts_with("Channel[") =>
                    {
                        format!("({a} == {b})")
                    }
                    Type::Record(name) => {
                        format!("gw_rec_eq_{}({a}, {b})", symbol("", name))
                    }
                    Type::Map(_) => format!("gc_map_eq({a}, {b})"),
                    Type::Array(_) | Type::Optional(_) | Type::Result(..) => format!("gc_arr_eq({a}, {b})"),
                    Type::Tuple(items) => {
                        let checks: Vec<String> = items.iter().enumerate().map(|(i, item)| {
                            format!("gc_slot_eq({a}[{i}], {b}[{i}], {}, {})", tag_of(item), aux_of(item))
                        }).collect();
                        format!("({})", checks.join(" && "))
                    }
                    _ => format!("({a} == {b})"),
                };
                if op == "==" {
                    equal
                } else {
                    format!("!({equal})")
                }
            }
            "+" | "-" | "*" | "/" if *ty == Type::Float => format!("({a} {op} {b})"),
            "%" if *ty == Type::Float => format!("gc_fmod({a}, {b})"),
            "<<" => format!("gc_shl({a}, {b})"),
            ">>" => format!("gc_shr({a}, {b})"),
            "&" | "|" | "^" => format!("({a} {op} {b})"),
            "+" | "-" if *ty == Type::Int && matches!(lit, Some(k) if k != i64::MIN) => {
                let k = lit.unwrap();
                match (op, k) {
                    (_, 0) => a.to_string(),
                    ("+", k) if k > 0 => format!("gc_add_lit_fast({a}, {k}LL, {pos})"),
                    ("+", k) => format!("gc_sub_lit_fast({a}, {}LL, {pos})", -k),
                    ("-", k) if k > 0 => format!("gc_sub_lit_fast({a}, {k}LL, {pos})"),
                    _ => format!("gc_add_lit_fast({a}, {}LL, {pos})", -k),
                }
            }
            "+" => format!("gc_add_fast({a}, {b}, {pos})"),
            "-" => format!("gc_sub_fast({a}, {b}, {pos})"),
            "*" => format!("gc_mul_fast({a}, {b}, {pos})"),
            "/" => format!("gc_div_fast({a}, {b}, {pos})"),
            "%" => format!("gc_mod_fast({a}, {b}, {pos})"),
            "<" | "<=" | ">" | ">=" => format!("({a} {op} {b})"),
            _ => unreachable!("unknown binary operator"),
        }
    }

    fn call_user(&mut self, name: &str, args: &[Expr], receiver: Option<String>, pos: u64) -> String {
        let f = self.program[name];
        let signature = self.types.signatures[name].clone();
        let skip = usize::from(receiver.is_some());
        let params = &signature[skip..];
        let defaults = &f.defaults[skip.min(f.defaults.len())..];
        let fixed = params.len() - usize::from(f.variadic);
        let mut values: Vec<Option<String>> = vec![None; fixed];
        let mut rest_values: Vec<String> = Vec::new();
        let mut rest_spreads: Vec<String> = Vec::new();
        let mut param_index = 0usize;
        for arg in args {
            if let ExprKind::Spread(inner) = &arg.kind {
                if f.variadic && param_index >= fixed {
                    rest_spreads.push(self.stage(inner));
                    param_index = fixed + 1;
                } else if let ExprKind::Array(items) = &inner.kind {
                    for item in items {
                        let value = self.stage(item);
                        if param_index < fixed {
                            values[param_index] = Some(value);
                        } else {
                            rest_values.push(value);
                        }
                        param_index += 1;
                    }
                } else {
                    unreachable!("checked spread");
                }
                continue;
            }
            let value = self.stage(arg);
            if param_index < fixed {
                values[param_index] = Some(value);
            } else {
                rest_values.push(value);
            }
            param_index += 1;
        }
        let mut call_args: Vec<String> = vec!["0".to_string()];
        if let Some(depth) = self.depth_arg() { call_args.push(depth); }
        if let Some(receiver) = receiver { call_args.push(receiver); }
        for index in 0..fixed {
            match values[index].take() {
                Some(value) => call_args.push(value),
                None => {
                    let default = defaults[index].as_ref().expect("checked default");
                    call_args.push(self.stage(default));
                }
            }
        }
        if f.variadic {
            let element = element_type(&params[fixed]).clone();
            let array = self.fresh();
            self.line(format!("gc_arr {array} = gc_array(0, {});", tag_of(&element)));
            if matches!(element, Type::Record(_)) {
                self.line(format!("{array}.aux = {};", aux_of(&element)));
            }
            for value in rest_values {
                let elem = self.fresh();
                self.line(format!("{} {elem} = {value};", c_type(&element)));
                self.line(format!("{array} = gc_append({array}, &{elem}, {});", tag_of(&element)));
            }
            for spread in rest_spreads {
                self.line(format!("{array} = gc_concat_arr({array}, {spread});"));
            }
            call_args.push(array);
        }
        let ret = &self.types.ret[name];
        if f.is_async {
            // Package arguments as closure cells and run on a thread.
            let closure = self.fresh();
            self.line(format!(
                "gc_rec {closure} = gc_record({});",
                call_args.len()
            ));
            self.line(format!(
                "{closure}[0].p = (void *)gw_async_thunk_{};",
                symbol("", name)
            ));
            let signature = self.types.signatures[name].clone();
            for (i, (value, ty)) in call_args.iter().skip(1).zip(&signature).enumerate() {
                let cell = self.fresh();
                self.line(format!("gc_rec {cell} = gc_record(1);"));
                self.line(format!("{cell}[0].{} = {value};", slot_member(ty)));
                self.line(format!("{closure}[{}].r = {cell};", i + 1));
            }
            let result = self.fresh();
            self.line(format!(
                "gc_rec {result} = gc_spawn({closure}, gw_async_thunk_{}, {}, {});",
                symbol("", name),
                future_tag(ret),
                aux_of(ret)
            ));
            return result;
        }
        let (ty, void) = (c_type(ret), *ret == Type::Void);
        self.enter(pos);
        let call = format!("{}({})", symbol("gw_f_", name), call_args.join(", "));
        if void {
            self.line(format!("{call};"));
            self.leave();
            String::from("0")
        } else {
            let result = self.fresh();
            self.line(format!("{ty} {result} = {call};"));
            self.leave();
            result
        }
    }

    fn call(&mut self, name: &str, args: &[Expr], pos: u64, src_pos: usize) -> String {
        if self.program.contains_key(name) {
            return self.call_user(name, args, None, pos);
        }
        if let Some(Type::Func(params, ret)) = self.types.local_calls.get(&(self.current_fn.clone(), src_pos)).cloned() {
            let fn_ty = Type::Func(params.clone(), ret.clone());
            let place = self.var_place(name, &fn_ty);
            let fn_value = self.fresh();
            self.line(format!("gc_rec {fn_value} = {place};"));
            let mut values = Vec::new();
            for arg in args { values.push(self.stage(arg)); }
            let mut param_types = vec!["void *".to_string()];
            let mut call_values = vec![fn_value.clone()];
            if let Some(depth) = self.depth_arg() {
                param_types.push("gc_int".to_string());
                call_values.push(depth);
            }
            param_types.extend(params.iter().map(|t| c_type(t).to_string()));
            let param_types = param_types.join(", ");
            call_values.extend(values);
            self.enter(pos);
            let call = format!("(({} (*)({})) {fn_value}[0].p)({})", c_type(&ret), param_types, call_values.join(", "));
            if *ret == Type::Void {
                self.line(format!("{call};"));
                self.leave();
                return "0".into();
            }
            let result = self.fresh();
            self.line(format!("{} {result} = {call};", c_type(&ret)));
            self.leave();
            return result;
        }
        if matches!(name, "map_get" | "map_has" | "map_del")
            && !self.types.externs.iter().any(|decl| decl.name == name)
            && args.len() == if name == "map_get" { 3 } else { 2 }
        {
            if let Some((part, arg, int_first)) = self
                .concat_int_key(&args[1])
                .map(|(p, a, f)| (p.clone(), a.clone(), f))
            {
                let map = self.stage(&args[0]);
                let (part, n) =
                    self.stage_concat_int_key(&part, &arg, int_first);
                let first = if int_first { 1 } else { 0 };
                return match name {
                    "map_has" => format!(
                        "gc_map_has_concat_int({map}, {part}, {n}, {first})"
                    ),
                    "map_del" => format!(
                        "gc_map_del_concat_int({map}, {part}, {n}, {first})"
                    ),
                    _ => {
                        let ty = match self.ty(&args[0]) {
                            Type::Map(value) => (**value).clone(),
                            _ => unreachable!("checked get"),
                        };
                        let fallback = self.stage(&args[2]);
                        let slot = self.fresh();
                        self.line(format!("gc_slot {slot};"));
                        self.line(format!(
                            "{slot}.{} = {fallback};",
                            slot_member(&ty)
                        ));
                        format!(
                            "gc_map_get_or_concat_int({map}, {part}, {n}, {first}, {slot}).{}",
                            slot_member(&ty)
                        )
                    }
                };
            }
        }
        let values: Vec<_> = args.iter().map(|e| self.stage(e)).collect();
        if let Some(decl) = self
            .types
            .externs
            .iter()
            .find(|decl| decl.name == name)
            .cloned()
        {
            if decl.variadic {
                // No wrapper exists to convert through, so fixed
                // record/callback arguments convert here, at the
                // call site, exactly as the fixed wrapper would.
                let fixed = decl.args.len().saturating_sub(1);
                self.line("gc_sandbox_require_process();".to_string());
                self.line("gc_note_extern_call();".to_string());
                let has_callback = decl.args[..fixed]
                    .iter()
                    .any(|(_, ty)| matches!(ty, Type::Func(..)));
                let mut call_args = Vec::new();
                let mut releases = Vec::new();
                let mut pins = Vec::new();
                for (i, (arg, value)) in args.iter().zip(&values).enumerate() {
                    let ty = if i < fixed {
                        decl.args[i].1.clone()
                    } else {
                        self.ty(arg).clone()
                    };
                    call_args.push(match ty {
                        Type::Str if has_callback => {
                            // Pin the copy after the call, like
                            // the fixed wrapper: the foreign side
                            // may retain it past this call.
                            let tmp = self.fresh();
                            self.line(format!(
                                "char *{tmp} = gc_cstr_alloc({value});"
                            ));
                            pins.push(tmp.clone());
                            tmp
                        }
                        Type::Str => format!("gc_cstr_alloc({value})"),
                        Type::Bool => format!("({value} ? 1 : 0)"),
                        Type::Record(record) => format!(
                            "gw_to_struct_{}({value})",
                            symbol("", &record)
                        ),
                        Type::Func(..) => {
                            let base =
                                format!("gw_cb_{}_{i}", symbol("", &decl.name));
                            let slot = self.fresh();
                            self.line(format!(
                                "int {slot} = gc_cb_claim(&{base}_pool, {value});"
                            ));
                            releases.push(format!(
                                "gc_cb_release(&{base}_pool, {slot});"
                            ));
                            format!(
                                "(({}) {base}_table[{slot}])",
                                self.c_abi_type(&ty)
                            )
                        }
                        _ => value.clone(),
                    });
                }
                let call = format!("{}({})", decl.name, call_args.join(", "));
                if decl.ret == Type::Void {
                    self.line(format!("{call};"));
                    for release in &releases {
                        self.line(release.clone());
                    }
                    for pin in &pins {
                        self.line(format!("gc_cstr_pin({pin});"));
                    }
                    return "0".into();
                }
                let tmp = self.fresh();
                self.line(format!(
                    "{} {tmp} = {call};",
                    self.c_abi_ret(&decl.ret)
                ));
                let converted = match &decl.ret {
                    Type::Str => format!("gc_from_cstr({tmp})"),
                    Type::Bool => format!("({tmp} != 0)"),
                    Type::Record(record) => format!(
                        "gw_from_struct_{}({tmp})",
                        symbol("", record)
                    ),
                    _ => tmp.clone(),
                };
                let out = self.fresh();
                self.line(format!(
                    "{} {out} = {converted};",
                    c_type(&decl.ret)
                ));
                for release in &releases {
                    self.line(release.clone());
                }
                for pin in &pins {
                    self.line(format!("gc_cstr_pin({pin});"));
                }
                return out;
            }
            let mut all = vec!["0".to_string()];
            all.extend(values);
            return format!("{}({})", symbol("gw_x_", name), all.join(", "));
        }
        match name {
            "spawn" => {
                let ret = self.types.spawn_sites
                    [&(self.current_fn.clone(), src_pos)]
                    .clone();
                format!(
                    "gc_spawn({}, gw_spawn_thunk_{}_{}, {}, {})",
                    values[0],
                    symbol("", &self.current_fn),
                    src_pos,
                    future_tag(&ret),
                    aux_of(&ret)
                )
            }
            _ if name.starts_with("channel[") => "gc_channel_new()".to_string(),
            "select_recv" => {
                // (index, value?): -1/none on timeout, throws
                // when every channel is closed and drained.
                let item = match self
                    .types
                    .expr
                    .get(&(self.current_fn.clone(), src_pos))
                    .cloned()
                {
                    Some(Type::Tuple(items)) => match &items[1] {
                        Type::Optional(inner) => (**inner).clone(),
                        _ => unreachable!("checked select_recv"),
                    },
                    _ => unreachable!("checked select_recv"),
                };
                let chans = self.fresh();
                let inits: Vec<String> = values[..values.len() - 1]
                    .iter()
                    .map(|value| value.clone())
                    .collect();
                self.line(format!(
                    "gc_rec {chans}[{}] = {{{}}};",
                    inits.len(),
                    inits.join(", ")
                ));
                let slot = self.fresh();
                let index = self.fresh();
                self.line(format!("gc_slot {slot};"));
                self.line(format!(
                    "gc_int {index} = gc_channel_select({chans}, {}LL, {}, &{slot});",
                    inits.len(),
                    values[values.len() - 1]
                ));
                let loc = pos;
                self.line(format!(
                    "if ({index} == -2) {{ gc_slot gw_err; gw_err.s = gc_string(\"recv on closed channel\", 22); gc_throw(gw_err, GC_STR, 0, {loc}); }}"
                ));
                let value = self.fresh();
                self.line(format!(
                    "{} {value} = {slot}.{};",
                    if item == Type::Void {
                        "gc_int"
                    } else {
                        c_type(&item)
                    },
                    channel_member(&item)
                ));
                let tuple = self.fresh();
                self.line(format!("gc_rec {tuple} = gc_record(2);"));
                self.line(format!("{tuple}[0].i = {index};"));
                self.line(format!(
                    "{tuple}[1].a = ({index} >= 0 ? gc_opt_some(&{value}, {}, {}) : gc_opt_none({}, {}));",
                    channel_tag(&item),
                    aux_of(&item),
                    channel_tag(&item),
                    aux_of(&item)
                ));
                tuple
            }
            "print" => {
                // One scalar argument prints directly, without
                // building a throwaway string first.
                if args.len() == 1 {
                    match self.ty(&args[0]) {
                        Type::Int => return format!("gc_print_int({})", values[0]),
                        Type::Str => return format!("gc_print_str({})", values[0]),
                        Type::Bool => return format!("gc_print_bool({})", values[0]),
                        Type::Float => {
                            return format!("gc_print_float({})", values[0])
                        }
                        Type::Bytes => {
                            return format!("gc_print_bytes({})", values[0])
                        }
                        _ => {}
                    }
                }
                let mut out = format!("gc_string({}, 0)", quoted(""));
                for (i, (arg, value)) in args.iter().zip(&values).enumerate() {
                    if i > 0 {
                        out = format!(
                            "gc_concat_fast({out}, gc_string({}, 1))",
                            quoted(" ")
                        );
                    }
                    let ty = self.ty(arg).clone();
                    out = if ty == Type::Int {
                        format!("gc_concat_int_fast({out}, {value})")
                    } else {
                        let text = if ty == Type::Bytes {
                            format!("gc_hex({value})")
                        } else {
                            self.value_to_str(&ty, value.clone())
                        };
                        format!("gc_concat_fast({out}, {text})")
                    };
                }
                format!("gc_print_str({out})")
            }
            "len" => match self.ty(&args[0]) {
                Type::Str => format!("gc_strlen({})", values[0]),
                Type::Bytes | Type::Array(_) => format!("{}.len", values[0]),
                Type::Map(_) => format!("gc_map_len({})", values[0]),
                Type::Optional(_) => format!("{}.len", values[0]),
                Type::Tuple(items) => format!("{}LL", items.len()),
                _ => unreachable!("invalid len operand"),
            },
            "map_has" => format!("gc_map_has({}, {})", values[0], values[1]),
            "map_del" => format!("gc_map_del({}, {})", values[0], values[1]),
            "map_keys" => format!("gc_map_keys({})", values[0]),
            "map_values" => format!("gc_map_values({})", values[0]),
            "map_get" => {
                let slot = self.fresh();
                let ty = match self.ty(&args[0]) {
                    Type::Map(value) => (**value).clone(),
                    _ => unreachable!("checked get"),
                };
                self.line(format!("gc_slot {slot};"));
                self.line(format!("{slot}.{} = {};", slot_member(&ty), values[2]));
                format!(
                    "gc_map_get_or({}, {}, {slot}).{}",
                    values[0],
                    values[1],
                    slot_member(&ty)
                )
            }
            "sum" | "cumsum" => {
                let suffix = if self.ty(&args[0]) == &Type::Array(Box::new(Type::Float)) {
                    "_float"
                } else {
                    ""
                };
                format!("gc_{name}{suffix}({}, {pos})", values[0])
            }
            "min" | "max" => match values.as_slice() {
                [array] => {
                    let suffix =
                        if self.ty(&args[0]) == &Type::Array(Box::new(Type::Float)) {
                            "_float"
                        } else {
                            ""
                        };
                    format!("gc_{name}_arr{suffix}({array}, {pos})")
                }
                [a, b] => {
                    let suffix = if self.ty(&args[0]) == &Type::Float {
                        "_float"
                    } else {
                        ""
                    };
                    format!("gc_{name}{suffix}({a}, {b})")
                }
                _ => unreachable!("invalid min/max arity"),
            },
            "range" => match values.as_slice() {
                [end] => format!("gc_range(0, {end}, {pos})"),
                [start, end] => format!("gc_range({start}, {end}, {pos})"),
                _ => unreachable!("invalid range arity"),
            },
            "str" => {
                let ty = self.ty(&args[0]).clone();
                self.value_to_str(&ty, values[0].clone())
            }
            "int" => match self.ty(&args[0]) {
                Type::Float => format!("gc_int_from_float({}, {pos})", values[0]),
                Type::Bool => format!("({} ? 1LL : 0LL)", values[0]),
                Type::Enum(_) => values[0].clone(),
                _ => format!("gc_parse_int({}, {pos})", values[0]),
            },
            "float" => match self.ty(&args[0]) {
                Type::Int => format!("gc_float_from_int({})", values[0]),
                Type::Bool => format!("({} ? 1.0 : 0.0)", values[0]),
                _ => format!("gc_parse_float({}, {pos})", values[0]),
            },
            "bool" => match self.ty(&args[0]) {
                Type::Str => format!("gc_parse_bool({}, {pos})", values[0]),
                _ => format!("({} != 0)", values[0]),
            },
            "type_name" => {
                let name = format!("{}", self.ty(&args[0]));
                format!("gc_string({}, {})", quoted(&name), name.len())
            }
            "bytes" => values[0].clone(),
            "append" => match self.ty(&args[0]) {
                Type::Bytes => format!("gc_append_byte({}, {})", values[0], values[1]),
                _ => {
                    if matches!(element_type(self.ty(&args[0])), Type::Int) {
                        return format!("gc_append_int({}, {})", values[0], values[1]);
                    }
                    let tag = tag_of(element_type(self.ty(&args[0])));
                    // Pass the element by address through a staged temporary.
                    let elem = self.fresh();
                    let ty = c_type(element_type(self.ty(&args[0])));
                    self.line(format!("{ty} {elem} = {};", values[1]));
                    format!("gc_append({}, &{elem}, {tag})", values[0])
                }
            },
            "slice" => match self.ty(&args[0]) {
                Type::Bytes => format!(
                    "gc_slice_bytes({}, {}, {}, {pos})",
                    values[0], values[1], values[2]
                ),
                _ => format!(
                    "gc_slice_arr({}, {}, {}, {pos})",
                    values[0], values[1], values[2]
                ),
            },
            "args" => "gc_args()".into(),
            "input" => match values.as_slice() {
                [] => "gc_input()".into(),
                [prompt] => format!("gc_input_prompt({prompt})"),
                _ => unreachable!(),
            },
            "term_raw" => format!("gc_term_raw({})", values[0]),
            "read_key" => format!("gc_read_key({})", values[0]),
            "write_str" => format!("gc_write_str({})", values[0]),
            "now" => "gc_now()".into(),
            "x25519_secret" => "gc_x25519_secret()".into(),
            "env" => format!("gc_env({})", values[0]),
            "read_file" => format!("gc_read_file({}, {pos})", values[0]),
            "read_bytes" => format!("gc_read_file({}, {pos})", values[0]),
            "exists" => format!("gc_exists({})", values[0]),
            "exit" => format!("gc_exit({})", values[0]),
            "sleep_ms" => format!("gc_sleep_ms({})", values[0]),
            "yield_now" => "gc_yield_now()".into(),
            "tcp_listen" => format!("gc_tcp_listen({})", values[0]),
            "tcp_accept" => format!("gc_tcp_accept({})", values[0]),
            "tcp_close" => format!("gc_tcp_close({})", values[0]),
            "tcp_port" => format!("gc_tcp_port({})", values[0]),
            "rand_bytes" => format!("gc_rand_bytes({}, {pos})", values[0]),
            "hex" => format!("gc_hex({})", values[0]),
            "unhex" => format!("gc_unhex({}, {pos})", values[0]),
            "sha256" => format!("gc_sha256({})", values[0]),
            "sha512" => format!("gc_sha512({})", values[0]),
            "x25519_public" => format!("gc_x25519_public({}, {pos})", values[0]),
            "write_file" => format!("gc_write_file({}, {}, 0)", values[0], values[1]),
            "append_file" => format!("gc_write_file({}, {}, 1)", values[0], values[1]),
            "write_bytes" => format!("gc_write_file({}, {}, 0)", values[0], values[1]),
            "hmac_sha256" => format!("gc_hmac_sha256({}, {})", values[0], values[1]),
            "x25519_shared" => {
                format!("gc_x25519_shared({}, {}, {pos})", values[0], values[1])
            }
            "tcp_connect" => format!("gc_tcp_connect({}, {})", values[0], values[1]),
            "tcp_send" => format!("gc_tcp_send({}, {})", values[0], values[1]),
            "tcp_recv" => format!("gc_tcp_recv({}, {})", values[0], values[1]),
            "contains" => format!("gc_contains({}, {})", values[0], values[1]),
            "starts_with" => format!("gc_starts_with({}, {})", values[0], values[1]),
            "ends_with" => format!("gc_ends_with({}, {})", values[0], values[1]),
            "index_of" => format!("gc_index_of({}, {})", values[0], values[1]),
            "substr" => format!(
                "gc_substr({}, {}, {}, {pos})",
                values[0], values[1], values[2]
            ),
            "hkdf_sha256" => format!(
                "gc_hkdf_sha256({}, {}, {}, {}, {pos})",
                values[0], values[1], values[2], values[3]
            ),
            "aes_gcm_encrypt" => format!(
                "gc_aes_gcm_encrypt({}, {}, {}, {}, {pos})",
                values[0], values[1], values[2], values[3]
            ),
            "aes_gcm_decrypt" => format!(
                "gc_aes_gcm_decrypt({}, {}, {}, {}, {pos})",
                values[0], values[1], values[2], values[3]
            ),
            "aes_cbc_encrypt" => format!(
                "gc_aes_cbc_encrypt({}, {}, {}, {pos})",
                values[0], values[1], values[2]
            ),
            "aes_cbc_decrypt" => format!(
                "gc_aes_cbc_decrypt({}, {}, {}, {pos})",
                values[0], values[1], values[2]
            ),
            "aes_gcm_decrypt_try" => format!(
                "gc_aes_gcm_decrypt_try({}, {}, {}, {})",
                values[0], values[1], values[2], values[3]
            ),
            "aes_cbc_decrypt_try" => format!(
                "gc_aes_cbc_decrypt_try({}, {}, {})",
                values[0], values[1], values[2]
            ),
            "chmod_file" => format!("gc_chmod_file({}, {})", values[0], values[1]),
            "rename_file" => format!("gc_rename_file({}, {})", values[0], values[1]),
            "delete_file" => format!("gc_delete_file({})", values[0]),
            "file_mode" => format!("gc_file_mode({})", values[0]),
            "make_dir" => format!("gc_make_dir({})", values[0]),
            "write_file_atomic" | "write_bytes_atomic" => format!(
                "gc_write_atomic({}, {}, {})",
                values[0], values[1], values[2]
            ),
            "now_ms" => "gc_now_ms()".into(),
            "tcp_connect_timeout" => format!(
                "gc_tcp_connect_timeout({}, {}, {})",
                values[0], values[1], values[2]
            ),
            "tcp_poll" => format!("gc_tcp_poll({}, {})", values[0], values[1]),
            "fd_poll" => format!("gc_fd_poll({}, {}, 0)", values[0], values[1]),
            "fd_poll_write" => format!("gc_fd_poll({}, {}, 1)", values[0], values[1]),
            "tcp_recv_timeout" => format!(
                "gc_tcp_recv_timeout({}, {}, {})",
                values[0], values[1], values[2]
            ),
            "tcp_send_nb" => format!("gc_tcp_send_nb({}, {})", values[0], values[1]),
            "tcp_set_nonblocking" => {
                format!("gc_tcp_set_nonblocking({}, {})", values[0], values[1])
            }
            "tcp_reactor_new" => "gc_tcp_reactor_new()".into(),
            "tcp_reactor_add" => format!(
                "gc_tcp_reactor_add({}, {}, {})",
                values[0], values[1], values[2]
            ),
            "tcp_reactor_mod" => format!(
                "gc_tcp_reactor_mod({}, {}, {})",
                values[0], values[1], values[2]
            ),
            "tcp_reactor_del" => {
                format!("gc_tcp_reactor_del({}, {})", values[0], values[1])
            }
            "tcp_reactor_wait" => {
                format!("gc_tcp_reactor_wait({}, {})", values[0], values[1])
            }
            "tcp_reactor_close" => {
                format!("gc_tcp_reactor_close({})", values[0])
            }
            "tcp_recv_nb" => {
                format!("gc_tcp_recv_nb({}, {})", values[0], values[1])
            }
            "zlib_compress" => format!(
                "gc_zlib_compress({}, {})",
                values[0],
                values.get(1).map_or("6", String::as_str)
            ),
            "gzip_compress" => format!(
                "gc_gzip_compress({}, {})",
                values[0],
                values.get(1).map_or("6", String::as_str)
            ),
            "zlib_decompress" => format!(
                "gc_zlib_decompress({}, {})",
                values[0],
                values.get(1).map_or("67108864", String::as_str)
            ),
            "gzip_decompress" => format!(
                "gc_gzip_decompress({}, {})",
                values[0],
                values.get(1).map_or("67108864", String::as_str)
            ),
            "ptr_null" => "((void *)0)".into(),
            "chr" => format!("gc_chr({})", values[0]),
            "ord" => format!("gc_ord({})", values[0]),
            "ptr_alloc" => format!("gc_ptr_alloc({})", values[0]),
            "ptr_free" => format!("({{ gc_sandbox_require_process(); gc_ptr_free({}); }})", values[0]),
            "ptr_from_int" => format!("gc_ptr_from_int({})", values[0]),
            "ptr_to_int" => format!("({{ gc_sandbox_require_process(); ((gc_int)(long long){}); }})", values[0]),
            "ptr_is_null" => format!("({} == 0)", values[0]),
            "ptr_read_int" => format!("gc_ptr_read_int({}, {})", values[0], values[1]),
            "ptr_write_int" => format!("gc_ptr_write_int({}, {}, {})", values[0], values[1], values[2]),
            "ptr_read_byte" => format!("gc_ptr_read_byte({}, {})", values[0], values[1]),
            "ptr_write_byte" => format!("gc_ptr_write_byte({}, {}, {})", values[0], values[1], values[2]),
            "ptr_read_ptr" => format!("gc_ptr_read_ptr({}, {})", values[0], values[1]),
            "ptr_write_ptr" => format!("gc_ptr_write_ptr({}, {}, {})", values[0], values[1], values[2]),
            "ptr_read_float" => format!("gc_ptr_read_float({}, {})", values[0], values[1]),
            "ptr_write_float" => format!("gc_ptr_write_float({}, {}, {})", values[0], values[1], values[2]),
            "str_ptr" => format!("({{ gc_sandbox_require_process(); gc_str_ptr({}); }})", values[0]),
            "ptr_str" => format!("gc_ptr_str({})", values[0]),
            "arena_mark" => "gc_arena_mark()".into(),
            "arena_used" => "gc_arena_used()".into(),
            "gc_collect" => "gc_collect()".into(),
            "gc_stats" => "gc_stats()".into(),
            "gc_set_threshold" => format!("gc_set_threshold({})", values[0]),
            "https_request" => format!(
                "gc_https_request /*gw-https*/ ({}, {}, {}, {}, {}, {})",
                values[0], values[1], values[2], values[3], values[4], values[5]
            ),
            "arena_reset" => format!("gc_arena_reset({})", values[0]),
            "regex_match" => format!("gc_regex_match({}, {}, {})", values[0], values[1], values.get(2).map_or("gc_string(\"\", 0)", String::as_str)),
            "regex_find" => format!("gc_regex_find({}, {}, {})", values[0], values[1], values.get(2).map_or("gc_string(\"\", 0)", String::as_str)),
            "regex_find_all" => format!("gc_regex_find_all({}, {}, {})", values[0], values[1], values.get(2).map_or("gc_string(\"\", 0)", String::as_str)),
            "regex_replace" => format!("gc_regex_replace({}, {}, {}, {})", values[0], values[1], values[2], values.get(3).map_or("gc_string(\"\", 0)", String::as_str)),
            "regex_split" => format!("gc_regex_split({}, {}, {})", values[0], values[1], values.get(2).map_or("gc_string(\"\", 0)", String::as_str)),
            "regex_valid" => format!("gc_regex_valid({}, {})", values[0], values.get(1).map_or("gc_string(\"\", 0)", String::as_str)),
            "split" => format!("gc_split({}, {})", values[0], values[1]),
            "join" => format!("gc_join({}, {}, {pos})", values[0], values[1]),
            "trim" => format!("gc_trim({})", values[0]),
            "trim_start" => format!("gc_trim_left({})", values[0]),
            "trim_end" => format!("gc_trim_right({})", values[0]),
            "lower" => format!("gc_lower({})", values[0]),
            "upper" => format!("gc_upper({})", values[0]),
            "replace" => format!("gc_replace({}, {}, {}, {pos})", values[0], values[1], values[2]),
            "repeat" => format!("gc_repeat({}, {}, {pos})", values[0], values[1]),
            "pad_start" => format!("gc_pad_start({}, {}, {})", values[0], values[1], values[2]),
            "pad_end" => format!("gc_pad_end({}, {}, {})", values[0], values[1], values[2]),
            "sort" => format!("gc_sort({}, {pos})", values[0]),
            "reverse" => format!("gc_reverse({}, {pos})", values[0]),
            "unique" => format!("gc_unique({}, {pos})", values[0]),
            "shuffle" => format!("gc_shuffle({}, {pos})", values[0]),
            "array_contains" | "array_index" => {
                let item = match self.ty(&args[0]) { Type::Array(item) => (**item).clone(), _ => unreachable!() };
                let slot = self.fresh();
                self.line(format!("gc_slot {slot};"));
                self.line(format!("{slot}.{} = {};", slot_member(&item), values[1]));
                if name == "array_contains" {
                    format!("gc_arr_contains({}, {slot}, {})", values[0], tag_of(&item))
                } else {
                    format!("gc_arr_find({}, {slot}, {})", values[0], tag_of(&item))
                }
            }
            "concat" => format!("gc_concat_arr({}, {})", values[0], values[1]),
            "first_opt" => {
                let item = match self.ty(&args[0]) { Type::Array(item) => (**item).clone(), _ => unreachable!() };
                format!("gc_first({}, {}, {})", values[0], tag_of(&item), aux_of(&item))
            }
            "last_opt" => {
                let item = match self.ty(&args[0]) { Type::Array(item) => (**item).clone(), _ => unreachable!() };
                format!("gc_last({}, {}, {})", values[0], tag_of(&item), aux_of(&item))
            }
            "choice" => {
                let item = match self.ty(&args[0]) { Type::Array(item) => (**item).clone(), _ => unreachable!() };
                format!("gc_choice({}, {pos}).{}", values[0], slot_member(&item))
            }
            "get_or" => {
                let item = match self.ty(&args[0]) { Type::Array(item) => (**item).clone(), _ => unreachable!() };
                let slot = self.fresh();
                self.line(format!("gc_slot {slot};"));
                self.line(format!("{slot}.{} = {};", slot_member(&item), values[2]));
                format!("gc_get_or({}, {}, {slot}, {}).{}", values[0], values[1], tag_of(&item), slot_member(&item))
            }
            "map_clear" => format!("gc_map_clear({})", values[0]),
            "map_merge" => format!("gc_map_merge({}, {})", values[0], values[1]),
            "floor" => format!("gc_floor({})", values[0]),
            "ceil" => format!("gc_ceil({})", values[0]),
            "round" => format!("gc_round({})", values[0]),
            "trunc" => format!("gc_trunc({})", values[0]),
            "sqrt" => format!("gc_sqrt({})", values[0]),
            "pow" => format!("gc_pow({}, {})", values[0], values[1]),
            "log" => format!("gc_log({})", values[0]),
            "exp" => format!("gc_exp({})", values[0]),
            "sin" => format!("gc_sin({})", values[0]),
            "cos" => format!("gc_cos({})", values[0]),
            "tan" => format!("gc_tan({})", values[0]),
            "asin" => format!("gc_asin({})", values[0]),
            "acos" => format!("gc_acos({})", values[0]),
            "atan" => format!("gc_atan({})", values[0]),
            "atan2" => format!("gc_atan2({}, {})", values[0], values[1]),
            "pi" => "3.141592653589793".into(),
            "e" => "2.718281828459045".into(),
            "abs" => match self.ty(&args[0]) {
                Type::Float => format!("gc_fabs({})", values[0]),
                _ => format!("gc_abs_int({})", values[0]),
            },
            "sign" => match self.ty(&args[0]) {
                Type::Float => format!("({0} > 0.0 ? 1.0 : {0} < 0.0 ? -1.0 : 0.0)", values[0]),
                _ => format!("({0} > 0 ? 1LL : {0} < 0 ? -1LL : 0LL)", values[0]),
            },
            "clamp" => match self.ty(&args[0]) {
                Type::Float => format!("gc_clamp_float({}, {}, {})", values[0], values[1], values[2]),
                _ => format!("gc_clamp_int({}, {}, {})", values[0], values[1], values[2]),
            },
            "rand_int" => format!("gc_rand_int({}, {}, {pos})", values[0], values[1]),
            "rand_float" => "gc_rand_float()".into(),
            "wall_ms" => "gc_wall_ms()".into(),
            "format_wib" | "format_utc7" => format!("gc_format_wib({})", values[0]),
            "date_parts" => format!("gc_date_parts_wib({})", values[0]),
            "parse_date" => format!("gc_parse_date({})", values[0]),
            "json_valid" => format!("gc_json_valid({})", values[0]),
            "json_get_str" => format!("gc_json_get_str({}, {}, {})", values[0], values[1], values[2]),
            "json_get_int" => format!("gc_json_get_int({}, {}, {})", values[0], values[1], values[2]),
            "json_get_float" => format!("gc_json_get_float({}, {}, {})", values[0], values[1], values[2]),
            "json_get_bool" => format!("gc_json_get_bool({}, {}, {})", values[0], values[1], values[2]),
            "json_keys" => format!("gc_json_keys_text({})", values[0]),
            "json_len" => format!("gc_json_len_text({})", values[0]),
            "json_escape" => format!("gc_json_escape({})", values[0]),
            "json_stringify" => {
                let ty = self.ty(&args[0]).clone();
                match &ty {
                    Type::Record(name) if name == "Json" => format!("gc_json_stringify({})", values[0]),
                    _ => {
                        let slot = self.fresh();
                        self.line(format!("gc_slot {slot};"));
                        self.line(format!("{slot}.{} = {};", slot_member(&ty), values[0]));
                        format!("gc_json_stringify_slot({slot}, {}, {})", tag_of(&ty), aux_of(&ty))
                    }
                }
            }
            "base64_encode" => format!("gc_base64_encode({})", values[0]),
            "base64_decode" => format!("gc_base64_decode({})", values[0]),
            "url_encode" => format!("gc_url_encode({})", values[0]),
            "url_decode" => format!("gc_url_decode({})", values[0]),
            "crc32" => format!("gc_crc32({})", values[0]),
            "sha1" => format!("gc_sha1({})", values[0]),
            "md5" => format!("gc_md5({})", values[0]),
            "path_join" => format!("gc_path_join({}, {})", values[0], values[1]),
            "path_basename" => format!("gc_path_basename({})", values[0]),
            "path_dirname" => format!("gc_path_dirname({})", values[0]),
            "path_extname" => format!("gc_path_ext({})", values[0]),
            "list_dir" => format!("gc_list_dir({})", values[0]),
            "is_dir" => format!("gc_is_dir({})", values[0]),
            "is_file" => format!("gc_is_file({})", values[0]),
            "file_size" => format!("gc_file_size({})", values[0]),
            "copy_file" => format!("gc_copy_file({}, {})", values[0], values[1]),
            "cwd" => "gc_cwd()".into(),
            "home_dir" => "gc_home_dir()".into(),
            "temp_dir" => "gc_temp_dir()".into(),
            "env_get" => format!("gc_env_get({}, {})", values[0], values[1]),
            "env_has" => format!("gc_env_has({})", values[0]),
            "env_set" => format!("gc_env_set({}, {})", values[0], values[1]),
            "run_cmd" => format!("gc_run_cmd({}, gc_string(\"\", 0), {}, {})", values[0], values[1], values[2]),
            "run_cmd_input" => format!("gc_run_cmd({}, {}, {}, {})", values[0], values[1], values[2], values[3]),
            "assert" => format!("gc_assert({}, {}, {pos})", values[0],
                values.get(1).map_or("gc_string(\"\", 0)", String::as_str)),
            "assert_eq" => {
                let ty = self.ty(&args[0]).clone();
                let a = self.fresh(); let b = self.fresh();
                self.line(format!("gc_slot {a}; {a}.{} = {};", slot_member(&ty), values[0]));
                self.line(format!("gc_slot {b}; {b}.{} = {};", slot_member(&ty), values[1]));
                format!("gc_assert_eq_slot({a}, {b}, {}, {}, {}, {pos})", tag_of(&ty), aux_of(&ty),
                    values.get(2).map_or("gc_string(\"\", 0)", String::as_str))
            }
            "format" => {
                let template = match &args[0].kind { ExprKind::Str(t) => t.clone(), _ => unreachable!() };
                let mut out = format!("gc_string({}, 0)", quoted(""));
                let mut rest = template.as_str();
                let mut auto = 0usize;
                while let Some(open) = rest.find('{') {
                    if open > 0 {
                        out = format!("gc_concat_fast({out}, gc_string({}, {}))", quoted(&rest[..open]), open);
                    }
                    if rest[open..].starts_with("{{") {
                        out = format!("gc_concat_fast({out}, gc_string({}, 1))", quoted("{"));
                        rest = &rest[open + 2..];
                        continue;
                    }
                    let close = rest[open..].find('}').expect("checked format template") + open;
                    let inside = &rest[open + 1..close];
                    let index = if inside.is_empty() { let i = auto; auto += 1; i } else { inside.parse::<usize>().expect("checked format index") };
                    let arg = &args[1 + index];
                    let ty = self.ty(arg).clone();
                    out = if ty == Type::Int {
                        format!(
                            "gc_concat_int_fast({out}, {})",
                            values[1 + index]
                        )
                    } else {
                        let text =
                            self.value_to_str(&ty, values[1 + index].clone());
                        format!("gc_concat_fast({out}, {text})")
                    };
                    rest = &rest[close + 1..];
                }
                if !rest.is_empty() {
                    out = format!("gc_concat_fast({out}, gc_string({}, {}))", quoted(rest), rest.len());
                }
                out
            }
            "is_none" => match self.ty(&args[0]) {
                Type::Result(..) => format!("({}.len == 2)", values[0]),
                _ => format!("({}.len == 0)", values[0]),
            },
            "unwrap_or" => {
                let inner = match self.ty(&args[0]) {
                    Type::Optional(inner) => (**inner).clone(),
                    Type::Result(ok, _) => (**ok).clone(),
                    _ => unreachable!(),
                };
                let result = self.fresh();
                self.line(format!("{} {result} = {};", c_type(&inner), values[1]));
                self.open(format!("if ({}.len == 1)", values[0]));
                if inner == Type::Int {
                    self.line(format!("{result} = gc_get_int({}, 0);", values[0]));
                } else {
                    self.line(format!("{result} = (({0} *){1}.data)[0];", c_type(&inner), values[0]));
                }
                self.close();
                result
            }
            "parse_int_try" => format!("gc_parse_int_try({})", values[0]),
            "parse_float_try" => format!("gc_parse_float_try({})", values[0]),
            "split_ws" => format!("gc_split_ws({})", values[0]),
            "count_substr" => format!("gc_count_substr({}, {})", values[0], values[1]),
            "log10" => format!("gc_log10({})", values[0]),
            "hypot" => format!("gc_hypot({}, {})", values[0], values[1]),
            "is_nan" => format!("gc_is_nan({})", values[0]),
            "is_inf" => format!("gc_is_inf({})", values[0]),
            "is_finite" => format!("gc_is_finite({})", values[0]),
            "gcd" => format!("gc_gcd({}, {})", values[0], values[1]),
            "path_stem" => format!("gc_path_stem({})", values[0]),
            "path_clean" => format!("gc_path_clean({})", values[0]),
            "path_is_absolute" => format!("gc_path_is_absolute({})", values[0]),
            "path_is_within" => format!("gc_path_is_within({}, {})", values[0], values[1]),
            "json_parse" => format!("gc_json_parse({})", values[0]),
            "json_null" => "gc_json_null()".into(),
            "json_bool" => format!("gc_json_bool({})", values[0]),
            "json_int" => format!("gc_json_int({})", values[0]),
            "json_float" => format!("gc_json_float({})", values[0]),
            "json_str" => format!("gc_json_str({})", values[0]),
            "json_array" => "gc_json_array()".into(),
            "json_object" => "gc_json_object()".into(),
            "json_push" => format!("gc_json_push({}, {})", values[0], values[1]),
            "json_set" => format!("gc_json_set({}, {}, {})", values[0], values[1], values[2]),
            "json_kind" => format!("gc_json_kind({})", values[0]),
            "json_get" => format!("gc_json_get({}, {})", values[0], values[1]),
            "json_at" => format!("gc_json_at({}, {})", values[0], values[1]),
            "json_as_str_or" => format!("gc_json_as_str_or({}, {})", values[0], values[1]),
            "json_as_int_or" => format!("gc_json_as_int_or({}, {})", values[0], values[1]),
            "json_as_float_or" => format!("gc_json_as_float_or({}, {})", values[0], values[1]),
            "json_as_bool_or" => format!("gc_json_as_bool_or({}, {})", values[0], values[1]),
            "test_new" => "gc_test_new()".into(),
            "test_check" => format!("gc_test_check({}, {}, {})", values[0], values[1], values[2]),
            "test_done" => format!("gc_test_done({})", values[0]),
            "duration_str" => format!("gc_duration_str({})", values[0]),
            "epoch_from_parts" => format!("gc_epoch_from_parts({}, {}, {}, {}, {}, {}, {})",
                values[0], values[1], values[2], values[3], values[4], values[5], values[6]),
            "iso8601" => format!("gc_iso8601_try({}, {})", values[0], values[1]),
            "ok" | "err" | "some" => {
                unreachable!("ok/err/some handled by coercion")
            }
            _ => unreachable!("unknown builtin {name}"),
        }
    }
}

/// Whether an extern resolves through the sqlite3 dlopen shim:
/// fixed arity and only scalar/pointer/string/fn types, which
/// the shim signature can spell. Record-typed or variadic
/// sqlite3 externs keep the direct prototype and link flag.
fn sqlite_dlopen(decl: &ExternDecl) -> bool {
    fn simple(ty: &Type) -> bool {
        matches!(
            ty,
            Type::Int
                | Type::Float
                | Type::Bool
                | Type::Str
                | Type::Ptr(_)
                | Type::Void
                | Type::Func(..)
        )
    }
    !decl.variadic
        && simple(&decl.ret)
        && decl.args.iter().all(|(_, ty)| simple(ty))
}
