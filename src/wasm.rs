//! WebAssembly text (WAT) backend.
//!
//! Supported subset: int (i64), float (f64), bool (i32, prints as
//! 1/0), str, [int], [str], [float], [bool], [Record], and [Enum]
//! (length-prefixed in linear memory;
//! array elements sit in 8-byte slots after the length, so a str,
//! record, or enum element is its pointer or variant index in the
//! low half of its slot; `append(xs, v)` copies the slots into a
//! fresh array, leaving the original unchanged, as natively), records
//! with int/float/bool/str/array/record/{str: int}/enum/optional
//! fields (one 8-byte slot per field, passed and returned as a
//! pointer), record methods, {str: int} maps (a handle cell
//! pointing at a growable entry table, so growth is visible
//! through every alias), enums (an i32 variant index; print and
//! str give "Status.Done", int gives 0 for the first variant and
//! 1 for any other, exactly as natively), and optionals
//! `T?` for any supported T (a pointer to an 8-byte cell holding
//! the value, or 0 for none; print and str give "none"/"some(x)"
//! for int/bool/str/enum inners), and results `T!` / `(T, E)!`
//! for supported T and E (a pointer to a 16-byte cell: an i32 tag,
//! 0 for ok and 1 for err, then the value in an 8-byte slot at
//! offset 8; `ok(x)`/`err(x)`, `if ok`, `try`, `is_none`,
//! `unwrap_or`, equality, and print/str as "ok(x)"/"err(x)").
//! Functions, locals,
//! if/while/for-range/for-array/for-map, match, if-let, if-ok, `??`,
//! `?.` field and method access, recursion, and print of numbers
//! and strings through the host
//! imports env.print_i64, env.print_f64, and env.print_str.
//! Anything outside the subset is a clear error naming the
//! construct, never a silent miscompile. Assemble with wat2wasm or
//! any WAT tool. Division by zero and a missing map key trap, the
//! way WebAssembly itself reports them.

use crate::syntax::{
    ConstDecl, EnumDecl, Expr, ExprKind, Function, Module, RecordDecl, Stmt, StmtKind, Type,
};
use std::collections::HashMap;

/// An element type an array literal/index/for can carry: the
/// scalars plus records (an i32 pointer) and enums (an i32
/// variant index), all in the low half of an 8-byte slot. The
/// parser spells an enum element Record(name) until normalized,
/// so both spellings count, as in `supported`.
fn is_array_elem(ty: &Type, ctx: &Ctx) -> bool {
    match ty {
        Type::Int | Type::Float | Type::Bool | Type::Str => true,
        Type::Record(name) => {
            ctx.records.contains_key(name.as_str()) || ctx.enums.contains_key(name.as_str())
        }
        Type::Enum(name) => ctx.enums.contains_key(name.as_str()),
        _ => false,
    }
}

fn supported(ty: &Type, ctx: &Ctx) -> bool {
    match ty {
        Type::Int | Type::Float | Type::Bool | Type::Str | Type::Void => true,
        Type::Array(inner) => is_array_elem(inner, ctx),
        Type::Map(value) => **value == Type::Int,
        // The parser spells every named type Record(name); an enum
        // name only becomes Type::Enum after checking, which the
        // wasm path does not run, so both spellings count here.
        Type::Record(name) => {
            ctx.records.contains_key(name.as_str()) || ctx.enums.contains_key(name.as_str())
        }
        Type::Enum(name) => ctx.enums.contains_key(name.as_str()),
        Type::Optional(inner) => {
            !matches!(**inner, Type::Void | Type::Optional(_)) && supported(inner, ctx)
        }
        Type::Result(ok, err) => {
            !matches!(**ok, Type::Void)
                && !matches!(**err, Type::Void)
                && supported(ok, ctx)
                && supported(err, ctx)
        }
        _ => false,
    }
}

fn wat_type(ty: &Type, ctx: &Ctx) -> Result<&'static str, String> {
    if !supported(ty, ctx) {
        return Err(format!("wasm subset: type {ty} is not supported yet"));
    }
    Ok(match ty {
        Type::Int => "i64",
        Type::Float => "f64",
        Type::Void => "",
        _ => "i32",
    })
}

/// `none` parses as a plain variable name; the checker gives it
/// meaning, and a local or const named `none` shadows it.
fn is_none_expr(e: &Expr, shadowed: bool) -> bool {
    match &e.kind {
        ExprKind::NoneLit => true,
        ExprKind::Var(name) => name == "none" && !shadowed,
        _ => false,
    }
}

fn load_instr(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "i64.load",
        Type::Float => "f64.load",
        _ => "i32.load",
    }
}

fn store_instr(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "i64.store",
        Type::Float => "f64.store",
        _ => "i32.store",
    }
}

fn kind_name(e: &Expr) -> &'static str {
    match &e.kind {
        ExprKind::Int(_) => "int literal",
        ExprKind::Float(_) => "float literal",
        ExprKind::Bool(_) => "bool literal",
        ExprKind::Str(_) => "string literal",
        ExprKind::Var(_) => "variable",
        ExprKind::Array(_) => "array literal",
        ExprKind::Index(_, _) => "index",
        ExprKind::Field(_, _) => "field access",
        ExprKind::Await(_) => "await",
        ExprKind::Move(_) => "move",
        ExprKind::Borrow(_) => "borrow",
        ExprKind::Record(_, _) => "record literal",
        ExprKind::Map(_) => "map literal",
        ExprKind::Unary(_, _) => "unary operator",
        ExprKind::Binary(_, _, _) => "binary operator",
        ExprKind::Choose(_, _, _) => "ternary",
        ExprKind::Call(_, _) => "call",
        ExprKind::CallExpr(_, _) => "call of a function value",
        ExprKind::MethodCall(_, _, _, _) => "method call",
        ExprKind::OptField(_, _) => "optional field access",
        ExprKind::Spread(_) => "spread",
        ExprKind::Slice(_, _, _) => "slice",
        ExprKind::Tuple(_) => "tuple",
        ExprKind::NoneLit => "none",
        ExprKind::Template(_) => "string interpolation",
        ExprKind::Comprehension(_, _, _, _) => "comprehension",
        ExprKind::Try(_) => "try",
        ExprKind::Reduce(_, _, _, _, _) => "reduction",
    }
}

struct Ctx<'a> {
    functions: HashMap<&'a str, &'a Function>,
    records: HashMap<&'a str, &'a RecordDecl>,
    enums: HashMap<&'a str, &'a EnumDecl>,
    consts: HashMap<&'a str, &'a ConstDecl>,
}

impl Ctx<'_> {
    /// Resolve the parser's Record(name) spelling of an enum type
    /// to Type::Enum(name), recursively, so type comparisons in
    /// this backend see one spelling only.
    fn norm(&self, ty: &Type) -> Type {
        match ty {
            Type::Record(name) if self.enums.contains_key(name.as_str()) => {
                Type::Enum(name.clone())
            }
            Type::Array(inner) => Type::Array(Box::new(self.norm(inner))),
            Type::Map(value) => Type::Map(Box::new(self.norm(value))),
            Type::Optional(inner) => Type::Optional(Box::new(self.norm(inner))),
            Type::Tuple(items) => {
                Type::Tuple(items.iter().map(|item| self.norm(item)).collect())
            }
            Type::Result(ok, err) => {
                Type::Result(Box::new(self.norm(ok)), Box::new(self.norm(err)))
            }
            Type::Func(params, ret) => Type::Func(
                params.iter().map(|param| self.norm(param)).collect(),
                Box::new(self.norm(ret)),
            ),
            other => other.clone(),
        }
    }

    fn const_type(&self, decl: &ConstDecl) -> Result<Type, String> {
        Ok(match &decl.value.kind {
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Str(_) => Type::Str,
            ExprKind::Unary(op, inner) if op == "-" => match &inner.kind {
                ExprKind::Int(_) => Type::Int,
                ExprKind::Float(_) => Type::Float,
                _ => {
                    return Err(format!(
                        "wasm subset: const '{}' is not a plain literal",
                        decl.name
                    ))
                }
            },
            _ => {
                return Err(format!(
                    "wasm subset: const '{}' is not a plain literal",
                    decl.name
                ))
            }
        })
    }

    /// Declared return type, or the type of an expression body
    /// (`fn f(x: int) = x + 1` parses with no declared return).
    fn ret_of(&self, function: &Function, depth: usize) -> Type {
        if let Some(ret) = &function.ret {
            return self.norm(ret);
        }
        if depth > 16 {
            return Type::Void;
        }
        if let [Stmt {
            kind: StmtKind::Return(Some(value)),
            ..
        }] = function.body.as_slice()
        {
            let locals: HashMap<String, Type> = function
                .args
                .iter()
                .map(|(name, ty)| (name.clone(), self.norm(ty)))
                .collect();
            if let Ok(ty) = self.infer(value, &locals, depth + 1) {
                return ty;
            }
        }
        Type::Void
    }

    fn infer(
        &self,
        e: &Expr,
        locals: &HashMap<String, Type>,
        depth: usize,
    ) -> Result<Type, String> {
        Ok(match &e.kind {
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Str(_) | ExprKind::Template(_) => Type::Str,
            ExprKind::Var(name) => match locals.get(name) {
                Some(ty) => ty.clone(),
                None => match self.consts.get(name.as_str()) {
                    Some(decl) => self.const_type(decl)?,
                    None if name == "none" => {
                        return Err(
                            "wasm subset: none needs an optional type context, as in let x: int? = none"
                                .into(),
                        );
                    }
                    None => {
                        return Err(format!("wasm subset: unknown variable '{name}'"));
                    }
                },
            },
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                self.infer(inner, locals, depth)?
            }
            ExprKind::Array(items) => {
                let first = items.first().ok_or(
                    "wasm subset: cannot infer the type of an empty array; annotate it, as in let xs: [int] = [] or let xs: [float] = []",
                )?;
                Type::Array(Box::new(self.infer(first, locals, depth)?))
            }
            ExprKind::Map(entries) => {
                let first = entries.first().ok_or(
                    "wasm subset: cannot infer the type of an empty map; annotate it, as in let m: {str: int} = {}",
                )?;
                Type::Map(Box::new(self.infer(&first.1, locals, depth)?))
            }
            ExprKind::Record(name, _) => {
                if !self.records.contains_key(name.as_str()) {
                    return Err(format!("wasm subset: unknown record '{name}'"));
                }
                Type::Record(name.clone())
            }
            ExprKind::Field(base, field) => {
                // `Status.Done`: an enum variant, not a field access.
                if let ExprKind::Var(name) = &base.kind {
                    if !locals.contains_key(name) {
                        if let Some(decl) = self.enums.get(name.as_str()) {
                            if !decl.variants.iter().any(|v| v == field) {
                                return Err(format!(
                                    "wasm subset: enum {name} has no variant '{field}'"
                                ));
                            }
                            return Ok(Type::Enum(name.clone()));
                        }
                    }
                }
                let base_ty = self.infer(base, locals, depth)?;
                let Type::Record(name) = &base_ty else {
                    return Err(format!(
                        "wasm subset: field '{field}' on {base_ty} is not supported yet"
                    ));
                };
                let decl = self.records[name.as_str()];
                decl.fields
                    .iter()
                    .find(|(fname, _)| fname == field)
                    .map(|(_, ty)| self.norm(ty))
                    .ok_or_else(|| {
                        format!("wasm subset: record {name} has no field '{field}'")
                    })?
            }
            ExprKind::OptField(base, field) => {
                let base_ty = self.infer(base, locals, depth)?;
                let Type::Optional(inner) = &base_ty else {
                    return Err(format!(
                        "wasm subset: '?.{field}' needs an optional record, got {base_ty}"
                    ));
                };
                let Type::Record(name) = &**inner else {
                    return Err(format!(
                        "wasm subset: '?.{field}' needs an optional record, got {base_ty}"
                    ));
                };
                let decl = self.records[name.as_str()];
                let field_ty = decl
                    .fields
                    .iter()
                    .find(|(fname, _)| fname == field)
                    .map(|(_, ty)| self.norm(ty))
                    .ok_or_else(|| {
                        format!("wasm subset: record {name} has no field '{field}'")
                    })?;
                // An already-optional field stays as it is (flattened).
                match field_ty {
                    Type::Optional(_) => field_ty,
                    other => Type::Optional(Box::new(other)),
                }
            }
            ExprKind::NoneLit => {
                return Err(
                    "wasm subset: none needs an optional type context, as in let x: int? = none"
                        .into(),
                );
            }
            ExprKind::Try(inner) => match self.infer(inner, locals, depth)? {
                Type::Result(ok, _) => *ok,
                other => {
                    return Err(format!(
                        "wasm subset: 'try' needs a result, got {other}"
                    ));
                }
            },
            ExprKind::Index(base, _) => match self.infer(base, locals, depth)? {
                Type::Array(inner) => *inner,
                Type::Map(value) => *value,
                Type::Str => Type::Str,
                other => {
                    return Err(format!(
                        "wasm subset: indexing {other} is not supported yet"
                    ));
                }
            },
            ExprKind::Unary(_, inner) => self.infer(inner, locals, depth)?,
            ExprKind::Binary(op, left, right) => match op.as_str() {
                "??" => {
                    let left_ty = self.infer(left, locals, depth)?;
                    let Type::Optional(inner) = &left_ty else {
                        return Err(format!(
                            "wasm subset: '??' needs an optional on the left, got {left_ty}"
                        ));
                    };
                    if is_none_expr(
                        right,
                        locals.contains_key("none")
                            || self.consts.contains_key("none"),
                    ) {
                        return Ok(left_ty);
                    }
                    let right_ty = self.infer(right, locals, depth)?;
                    if right_ty == **inner {
                        (**inner).clone()
                    } else if right_ty == left_ty {
                        left_ty
                    } else {
                        return Err(format!(
                            "wasm subset: '??' fallback is {right_ty}, expected {} or {left_ty}",
                            **inner
                        ));
                    }
                }
                "&&" | "||" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "in" => Type::Bool,
                "+" => {
                    let left_ty = self.infer(left, locals, depth)?;
                    if left_ty == Type::Str {
                        Type::Str
                    } else {
                        left_ty
                    }
                }
                _ => self.infer(left, locals, depth)?,
            },
            ExprKind::Choose(_, yes, no) => {
                let yes_ty = self.infer(yes, locals, depth).ok();
                let no_ty = self.infer(no, locals, depth).ok();
                match (yes_ty, no_ty) {
                    (Some(a), Some(b)) if a == b => a,
                    (Some(Type::Optional(inner)), Some(b)) if *inner == b => {
                        Type::Optional(inner)
                    }
                    (Some(a), Some(Type::Optional(inner))) if a == *inner => {
                        Type::Optional(inner)
                    }
                    (Some(a), None)
                        if is_none_expr(
                            no,
                            locals.contains_key("none")
                                || self.consts.contains_key("none"),
                        ) =>
                    {
                        match a {
                            Type::Optional(_) => a,
                            other => Type::Optional(Box::new(other)),
                        }
                    }
                    (None, Some(b))
                        if is_none_expr(
                            yes,
                            locals.contains_key("none")
                                || self.consts.contains_key("none"),
                        ) =>
                    {
                        match b {
                            Type::Optional(_) => b,
                            other => Type::Optional(Box::new(other)),
                        }
                    }
                    (Some(a @ Type::Result(..)), None)
                        if matches!(&no.kind, ExprKind::Call(name, _) if name == "ok" || name == "err") =>
                    {
                        a
                    }
                    (None, Some(b @ Type::Result(..)))
                        if matches!(&yes.kind, ExprKind::Call(name, _) if name == "ok" || name == "err") =>
                    {
                        b
                    }
                    (Some(a), _) => a,
                    (None, Some(b)) => b,
                    (None, None) => self.infer(yes, locals, depth)?,
                }
            }
            ExprKind::Call(name, args) => match name.as_str() {
                "print" => Type::Void,
                "len" | "int" => Type::Int,
                "float" | "sqrt" | "floor" | "ceil" | "trunc" => Type::Float,
                "bool" | "map_has" | "map_del" | "map_clear" | "is_none" => Type::Bool,
                "ok" | "err" => {
                    return Err(format!(
                        "wasm subset: {name}(...) needs a result type context, as in let x: int! = {name}(...)"
                    ));
                }
                "unwrap_or" => match args.first() {
                    Some(arg) => match self.infer(arg, locals, depth)? {
                        Type::Optional(inner) | Type::Result(inner, _) => *inner,
                        other => {
                            return Err(format!(
                                "wasm subset: unwrap_or needs an optional or result, got {other}"
                            ));
                        }
                    },
                    None => return Err("wasm subset: unwrap_or needs arguments".into()),
                },
                "str" => Type::Str,
                "sum" => match args.first() {
                    Some(arg) => match self.infer(arg, locals, depth)? {
                        Type::Array(inner) => *inner,
                        other => {
                            return Err(format!(
                                "wasm subset: sum of {other} is not supported yet"
                            ));
                        }
                    },
                    None => return Err("wasm subset: sum needs one argument".into()),
                },
                "abs" | "min" | "max" => match args.first() {
                    Some(arg) => self.infer(arg, locals, depth)?,
                    None => return Err(format!("wasm subset: {name} needs an argument")),
                },
                "append" => {
                    if args.len() != 2 {
                        return Err(
                            "wasm subset: append needs an array and a value".into(),
                        );
                    }
                    match self.infer(&args[0], locals, depth) {
                        Ok(Type::Array(inner)) => {
                            if let Ok(value_ty) = self.infer(&args[1], locals, depth) {
                                if value_ty != *inner {
                                    return Err(format!(
                                        "wasm subset: append of {value_ty} into [{inner}] is not supported yet"
                                    ));
                                }
                            }
                            Type::Array(inner)
                        }
                        Ok(other) => {
                            return Err(format!(
                                "wasm subset: append on {other} is not supported yet (only arrays)"
                            ));
                        }
                        // append([], v): the element type comes
                        // from the value, as natively.
                        Err(_) => {
                            Type::Array(Box::new(self.infer(&args[1], locals, depth)?))
                        }
                    }
                }
                "map_values" => Type::Array(Box::new(Type::Int)),
                "map_merge" => Type::Map(Box::new(Type::Int)),
                "map_get" => match args.first() {
                    Some(arg) => match self.infer(arg, locals, depth)? {
                        Type::Map(value) => *value,
                        other => {
                            return Err(format!(
                                "wasm subset: map_get on {other} is not supported yet"
                            ));
                        }
                    },
                    None => return Err("wasm subset: map_get needs arguments".into()),
                },
                _ => match self.functions.get(name.as_str()) {
                    Some(function) => self.ret_of(function, depth + 1),
                    None => {
                        return Err(format!(
                            "wasm subset: call to '{name}' (only user functions and the supported builtins)"
                        ));
                    }
                },
            },
            ExprKind::MethodCall(base, method, _, optional) => {
                let base_ty = self.infer(base, locals, depth)?;
                let record_ty = if *optional {
                    match &base_ty {
                        Type::Optional(inner) => (**inner).clone(),
                        other => {
                            return Err(format!(
                                "wasm subset: '?.{method}()' needs an optional record, got {other}"
                            ));
                        }
                    }
                } else {
                    base_ty.clone()
                };
                let Type::Record(name) = &record_ty else {
                    return Err(format!(
                        "wasm subset: method '{method}' on {base_ty} is not supported yet"
                    ));
                };
                let full = format!("{name}.{method}");
                let ret = match self.functions.get(full.as_str()) {
                    Some(function) => self.ret_of(function, depth + 1),
                    None => {
                        return Err(format!(
                            "wasm subset: record {name} has no method '{method}'"
                        ));
                    }
                };
                if *optional {
                    match ret {
                        Type::Optional(_) | Type::Void => ret,
                        other => Type::Optional(Box::new(other)),
                    }
                } else {
                    ret
                }
            }
            other => {
                let _ = other;
                return Err(format!(
                    "wasm subset: {} is not supported yet",
                    kind_name(e)
                ));
            }
        })
    }
}

struct Emitter<'a> {
    ctx: &'a Ctx<'a>,
    locals: HashMap<String, Type>,
    out: String,
    depth: usize,
    literals: Vec<(i32, String)>,
    next_addr: i32,
    temps: Vec<&'static str>,
    loops: Vec<(String, String)>,
    loop_seq: usize,
    ret: Type,
}

impl Emitter<'_> {
    fn line(&mut self, text: &str) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn fresh(&mut self, ty: &'static str) -> String {
        let name = format!("t{}", self.temps.len());
        self.temps.push(ty);
        name
    }

    fn infer(&self, e: &Expr) -> Result<Type, String> {
        self.ctx.infer(e, &self.locals, 0)
    }

    /// Float remainder with C fmod semantics: a - trunc(a / b) * b.
    /// The operands are already in the two f64 temps.
    fn float_rem(&mut self, a: &str, b: &str) {
        self.line(&format!("local.get ${a}"));
        self.line(&format!("local.get ${a}"));
        self.line(&format!("local.get ${b}"));
        self.line("f64.div");
        self.line("f64.trunc");
        self.line(&format!("local.get ${b}"));
        self.line("f64.mul");
        self.line("f64.sub");
    }

    /// Combine the value already on the stack (the old value) with
    /// `value` under a compound-assignment operator.
    fn compound(&mut self, ty: &Type, op: &str, value: &Expr) -> Result<(), String> {
        if *ty == Type::Float && op == "%" {
            let a = self.fresh("f64");
            self.line(&format!("local.set ${a}"));
            self.expr(value)?;
            let b = self.fresh("f64");
            self.line(&format!("local.set ${b}"));
            self.float_rem(&a, &b);
            return Ok(());
        }
        self.expr(value)?;
        self.binary_instr(ty, op)
    }

    fn binary_instr(&mut self, ty: &Type, op: &str) -> Result<(), String> {
        let instr = match (ty, op) {
            (Type::Str, "+") => "call $str_concat",
            (Type::Float, "+") => "f64.add",
            (Type::Float, "-") => "f64.sub",
            (Type::Float, "*") => "f64.mul",
            (Type::Float, "/") => "f64.div",
            (Type::Int, "+") => "i64.add",
            (Type::Int, "-") => "i64.sub",
            (Type::Int, "*") => "i64.mul",
            (Type::Int, "/") => "i64.div_s",
            (Type::Int, "%") => "i64.rem_s",
            (Type::Int, "&") => "i64.and",
            (Type::Int, "|") => "i64.or",
            (Type::Int, "^") => "i64.xor",
            (Type::Int, "<<") => "i64.shl",
            (Type::Int, ">>") => "i64.shr_s",
            _ => {
                return Err(format!(
                    "wasm subset: operator '{op}' on {ty} is not supported yet"
                ));
            }
        };
        self.line(instr);
        Ok(())
    }

    fn str_literal(&mut self, text: &str) {
        let addr = self.next_addr;
        self.next_addr += 4 + text.len() as i32;
        self.literals.push((addr, text.to_string()));
        self.line(&format!("i32.const {addr}"));
    }

    /// Box the value already on the stack into a fresh optional
    /// cell (8 bytes, the value in the first slot) and leave the
    /// cell pointer on the stack.
    fn box_value(&mut self, inner: &Type) -> Result<(), String> {
        let value = self.fresh(wat_type(inner, self.ctx)?);
        self.line(&format!("local.set ${value}"));
        let cell = self.fresh("i32");
        self.line("i32.const 8");
        self.line("call $alloc");
        self.line(&format!("local.set ${cell}"));
        self.line(&format!("local.get ${cell}"));
        self.line(&format!("local.get ${value}"));
        self.line(store_instr(inner));
        self.line(&format!("local.get ${cell}"));
        Ok(())
    }

    /// Box the value already on the stack into a fresh result
    /// cell (16 bytes: i32 tag 0=ok/1=err, value at offset 8)
    /// and leave the cell pointer on the stack.
    fn box_result(&mut self, tag: i32, inner: &Type) -> Result<(), String> {
        let value = self.fresh(wat_type(inner, self.ctx)?);
        self.line(&format!("local.set ${value}"));
        let cell = self.fresh("i32");
        self.line("i32.const 16");
        self.line("call $alloc");
        self.line(&format!("local.set ${cell}"));
        self.line(&format!("local.get ${cell}"));
        self.line(&format!("i32.const {tag}"));
        self.line("i32.store");
        self.line(&format!("local.get ${cell}"));
        self.line("i32.const 8");
        self.line("i32.add");
        self.line(&format!("local.get ${value}"));
        self.line(store_instr(inner));
        self.line(&format!("local.get ${cell}"));
        Ok(())
    }

    /// Emit `e` where a value of type `expected` is needed. This is
    /// where optional coercion happens: `none` becomes 0 and a
    /// plain T is boxed into a T? cell. A plain type mismatch is
    /// an error here, because `gw wasm` does not run the checker.
    fn expr_expected(&mut self, e: &Expr, expected: &Type) -> Result<(), String> {
        let expected = &self.ctx.norm(expected);
        if let Type::Result(ok, err) = expected {
            if let ExprKind::Call(name, args) = &e.kind {
                if (name == "ok" || name == "err") && args.len() == 1 {
                    let (tag, inner) = if name == "ok" {
                        (0, (**ok).clone())
                    } else {
                        (1, (**err).clone())
                    };
                    self.expr_expected(&args[0], &inner)?;
                    return self.box_result(tag, &inner);
                }
            }
            match self.infer(e) {
                Ok(ty) if ty == *expected => return self.expr(e),
                Ok(ty) => {
                    return Err(format!(
                        "wasm subset: expected {expected}, got {ty}"
                    ));
                }
                Err(_) => return self.expr(e),
            }
        }
        if let Type::Optional(inner) = expected {
            if is_none_expr(
                e,
                self.locals.contains_key("none")
                    || self.ctx.consts.contains_key("none"),
            ) {
                self.line("i32.const 0");
                return Ok(());
            }
            match self.infer(e) {
                Ok(ty) if ty == *expected => return self.expr(e),
                Ok(ty) if ty == **inner => {
                    self.expr(e)?;
                    return self.box_value(inner);
                }
                Err(_)
                    if matches!(&**inner, Type::Result(..))
                        && matches!(&e.kind, ExprKind::Call(name, _) if name == "ok" || name == "err") =>
                {
                    self.expr_expected(e, inner)?;
                    return self.box_value(inner);
                }
                Ok(ty) => {
                    return Err(format!(
                        "wasm subset: expected {expected}, got {ty}"
                    ));
                }
                Err(_) => {
                    // An empty array/map literal has no inferable
                    // type of its own; box it when that is the inner.
                    let empty_literal = match &e.kind {
                        ExprKind::Array(items) => items.is_empty(),
                        ExprKind::Map(entries) => entries.is_empty(),
                        _ => false,
                    };
                    if empty_literal
                        && matches!(&**inner, Type::Array(_) | Type::Map(_))
                    {
                        self.expr(e)?;
                        return self.box_value(inner);
                    }
                    return self.expr(e);
                }
            }
        }
        if let Ok(ty) = self.infer(e) {
            if ty != *expected {
                return Err(format!(
                    "wasm subset: expected {expected}, got {ty}"
                ));
            }
        }
        self.expr(e)
    }

    /// Convert the value already on the stack to a str pointer,
    /// matching native print/str formatting: "Status.Done",
    /// "true"/"false", "none"/"some(x)".
    fn str_of_value(&mut self, ty: &Type) -> Result<(), String> {
        match ty {
            Type::Str => Ok(()),
            Type::Int => {
                self.line("call $i64_to_str");
                Ok(())
            }
            Type::Bool => {
                self.line("if (result i32)");
                self.depth += 1;
                self.str_literal("true");
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.str_literal("false");
                self.depth -= 1;
                self.line("end");
                Ok(())
            }
            Type::Enum(name) => {
                let decl = *self.ctx.enums.get(name.as_str()).ok_or_else(|| {
                    format!("wasm subset: unknown enum '{name}'")
                })?;
                if decl.variants.is_empty() {
                    return Err(format!("wasm subset: enum {name} has no variants"));
                }
                let tmp = self.fresh("i32");
                self.line(&format!("local.set ${tmp}"));
                let (last, rest) = decl.variants.split_last().unwrap();
                for (i, variant) in rest.iter().enumerate() {
                    self.line(&format!("local.get ${tmp}"));
                    self.line(&format!("i32.const {i}"));
                    self.line("i32.eq");
                    self.line("if (result i32)");
                    self.depth += 1;
                    self.str_literal(&format!("{name}.{variant}"));
                    self.depth -= 1;
                    self.line("else");
                    self.depth += 1;
                }
                self.str_literal(&format!("{name}.{last}"));
                for _ in rest {
                    self.depth -= 1;
                    self.line("end");
                }
                Ok(())
            }
            Type::Optional(inner)
                if matches!(
                    &**inner,
                    Type::Int | Type::Bool | Type::Str | Type::Enum(_)
                ) =>
            {
                let tmp = self.fresh("i32");
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.eqz");
                self.line("if (result i32)");
                self.depth += 1;
                self.str_literal("none");
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.str_literal("some(");
                self.line(&format!("local.get ${tmp}"));
                self.line(load_instr(inner));
                self.str_of_value(inner)?;
                self.line("call $str_concat");
                self.str_literal(")");
                self.line("call $str_concat");
                self.depth -= 1;
                self.line("end");
                Ok(())
            }
            Type::Result(ok, err)
                if matches!(
                    &**ok,
                    Type::Int | Type::Bool | Type::Str | Type::Enum(_) | Type::Optional(_) | Type::Result(..)
                ) && matches!(
                    &**err,
                    Type::Int | Type::Bool | Type::Str | Type::Enum(_) | Type::Optional(_) | Type::Result(..)
                ) =>
            {
                let (ok, err) = ((**ok).clone(), (**err).clone());
                let tmp = self.fresh("i32");
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.load");
                self.line("if (result i32)");
                self.depth += 1;
                self.str_literal("err(");
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.const 8");
                self.line("i32.add");
                self.line(load_instr(&err));
                self.str_of_value(&err)?;
                self.line("call $str_concat");
                self.str_literal(")");
                self.line("call $str_concat");
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.str_literal("ok(");
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.const 8");
                self.line("i32.add");
                self.line(load_instr(&ok));
                self.str_of_value(&ok)?;
                self.line("call $str_concat");
                self.str_literal(")");
                self.line("call $str_concat");
                self.depth -= 1;
                self.line("end");
                Ok(())
            }
            other => Err(format!(
                "wasm subset: str({other}) formatting is not supported yet"
            )),
        }
    }

    fn expr(&mut self, e: &Expr) -> Result<(), String> {
        match &e.kind {
            ExprKind::Int(n) => self.line(&format!("i64.const {n}")),
            ExprKind::Float(x) => self.line(&format!("f64.const {x:?}")),
            ExprKind::Bool(b) => self.line(&format!("i32.const {}", i32::from(*b))),
            ExprKind::Var(name) => {
                if self.locals.contains_key(name) {
                    self.line(&format!("local.get ${name}"));
                } else if let Some(decl) = self.ctx.consts.get(name.as_str()) {
                    let value = decl.value.clone();
                    self.expr(&value)?;
                } else if name == "none" {
                    return Err(
                        "wasm subset: none needs an optional type context, as in let x: int? = none"
                            .into(),
                    );
                } else {
                    return Err(format!("wasm subset: unknown variable '{name}'"));
                }
            }
            ExprKind::Try(inner) => {
                let inner_ty = self.infer(inner)?;
                let Type::Result(ok, err) = &inner_ty else {
                    return Err(format!(
                        "wasm subset: 'try' needs a result, got {inner_ty}"
                    ));
                };
                let (ok, err) = ((**ok).clone(), (**err).clone());
                let ret = self.ret.clone();
                let Type::Result(_, ret_err) = &ret else {
                    return Err(
                        "wasm subset: 'try' needs the enclosing function to return a result"
                            .into(),
                    );
                };
                if **ret_err != err {
                    return Err(format!(
                        "wasm subset: 'try' error type {err} does not match the enclosing result error type {ret_err}"
                    ));
                }
                let tmp = self.fresh("i32");
                self.expr(inner)?;
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.load");
                self.line("if");
                self.depth += 1;
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.const 8");
                self.line("i32.add");
                self.line(load_instr(&err));
                self.box_result(1, &err)?;
                self.line("return");
                self.depth -= 1;
                self.line("end");
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.const 8");
                self.line("i32.add");
                self.line(load_instr(&ok));
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => self.expr(inner)?,
            ExprKind::Unary(op, inner) => {
                let ty = self.infer(inner)?;
                match (op.as_str(), &ty) {
                    ("-", Type::Int) => {
                        self.line("i64.const 0");
                        self.expr(inner)?;
                        self.line("i64.sub");
                    }
                    ("-", Type::Float) => {
                        self.expr(inner)?;
                        self.line("f64.neg");
                    }
                    ("~", Type::Int) => {
                        self.expr(inner)?;
                        self.line("i64.const -1");
                        self.line("i64.xor");
                    }
                    ("!", Type::Bool) => {
                        self.expr(inner)?;
                        self.line("i32.eqz");
                    }
                    _ => {
                        return Err(format!(
                            "wasm subset: unary '{op}' on {ty} is not supported yet"
                        ));
                    }
                }
            }
            ExprKind::Binary(op, left, right) => {
                if op == "&&" || op == "||" {
                    self.expr(left)?;
                    self.line("if (result i32)");
                    self.depth += 1;
                    if op == "&&" {
                        self.expr(right)?;
                    } else {
                        self.line("i32.const 1");
                    }
                    self.depth -= 1;
                    self.line("else");
                    self.depth += 1;
                    if op == "&&" {
                        self.line("i32.const 0");
                    } else {
                        self.expr(right)?;
                    }
                    self.depth -= 1;
                    self.line("end");
                    return Ok(());
                }
                if op == "in" {
                    let right_ty = self.infer(right)?;
                    if right_ty != Type::Map(Box::new(Type::Int)) {
                        return Err(format!(
                            "wasm subset: 'in' on {right_ty} is not supported yet (only key in {{str: int}})"
                        ));
                    }
                    self.expr(right)?;
                    self.expr(left)?;
                    self.line("call $map_has");
                    return Ok(());
                }
                if op == "??" {
                    // Short-circuit: the fallback runs only for none.
                    let result_ty = self.infer(e)?;
                    let left_ty = self.infer(left)?;
                    let Type::Optional(inner) = &left_ty else {
                        return Err(format!(
                            "wasm subset: '??' needs an optional on the left, got {left_ty}"
                        ));
                    };
                    let inner = (**inner).clone();
                    let tmp = self.fresh("i32");
                    self.expr(left)?;
                    self.line(&format!("local.set ${tmp}"));
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.eqz");
                    self.line(&format!(
                        "if (result {})",
                        wat_type(&result_ty, self.ctx)?
                    ));
                    self.depth += 1;
                    self.expr_expected(right, &result_ty)?;
                    self.depth -= 1;
                    self.line("else");
                    self.depth += 1;
                    if result_ty == left_ty {
                        self.line(&format!("local.get ${tmp}"));
                    } else {
                        self.line(&format!("local.get ${tmp}"));
                        self.line(load_instr(&inner));
                    }
                    self.depth -= 1;
                    self.line("end");
                    return Ok(());
                }
                let left_ty = self.infer(left)?;
                let right_ty = self.infer(right)?;
                if left_ty != right_ty {
                    return Err(format!(
                        "wasm subset: operator '{op}' on {left_ty} and {right_ty} is not supported yet"
                    ));
                }
                if op == "==" || op == "!=" {
                    match &left_ty {
                        Type::Str => {
                            self.expr(left)?;
                            self.expr(right)?;
                            self.line("call $str_eq");
                        }
                        Type::Int | Type::Float | Type::Bool | Type::Enum(_) => {
                            self.expr(left)?;
                            self.expr(right)?;
                            let prefix = match left_ty {
                                Type::Int => "i64",
                                Type::Float => "f64",
                                _ => "i32",
                            };
                            self.line(&format!(
                                "{prefix}.{}",
                                if op == "==" { "eq" } else { "ne" }
                            ));
                            return Ok(());
                        }
                        Type::Result(ok, err) => {
                            let (ok, err) = ((**ok).clone(), (**err).clone());
                            if !matches!(
                                ok,
                                Type::Int | Type::Float | Type::Bool | Type::Str | Type::Enum(_)
                            ) || !matches!(
                                err,
                                Type::Int | Type::Float | Type::Bool | Type::Str | Type::Enum(_)
                            ) {
                                return Err(format!(
                                    "wasm subset: structural equality on {left_ty} is not supported yet"
                                ));
                            }
                            let a = self.fresh("i32");
                            self.expr(left)?;
                            self.line(&format!("local.set ${a}"));
                            let b = self.fresh("i32");
                            self.expr(right)?;
                            self.line(&format!("local.set ${b}"));
                            self.line(&format!("local.get ${a}"));
                            self.line("i32.load");
                            self.line(&format!("local.get ${b}"));
                            self.line("i32.load");
                            self.line("i32.ne");
                            self.line("if (result i32)");
                            self.depth += 1;
                            self.line("i32.const 0");
                            self.depth -= 1;
                            self.line("else");
                            self.depth += 1;
                            // Same tag: compare the value slot with
                            // the ok or err type as appropriate.
                            self.line(&format!("local.get ${a}"));
                            self.line("i32.load");
                            self.line("if (result i32)");
                            self.depth += 1;
                            for (tmp, ty) in [(&a, &err), (&b, &err)] {
                                self.line(&format!("local.get ${tmp}"));
                                self.line("i32.const 8");
                                self.line("i32.add");
                                self.line(load_instr(ty));
                            }
                            match err {
                                Type::Str => self.line("call $str_eq"),
                                Type::Int => self.line("i64.eq"),
                                Type::Float => self.line("f64.eq"),
                                _ => self.line("i32.eq"),
                            }
                            self.depth -= 1;
                            self.line("else");
                            self.depth += 1;
                            for (tmp, ty) in [(&a, &ok), (&b, &ok)] {
                                self.line(&format!("local.get ${tmp}"));
                                self.line("i32.const 8");
                                self.line("i32.add");
                                self.line(load_instr(ty));
                            }
                            match ok {
                                Type::Str => self.line("call $str_eq"),
                                Type::Int => self.line("i64.eq"),
                                Type::Float => self.line("f64.eq"),
                                _ => self.line("i32.eq"),
                            }
                            self.depth -= 1;
                            self.line("end");
                            self.depth -= 1;
                            self.line("end");
                        }
                        Type::Optional(inner) => {
                            let inner = (**inner).clone();
                            if !matches!(
                                inner,
                                Type::Int
                                    | Type::Float
                                    | Type::Bool
                                    | Type::Str
                                    | Type::Enum(_)
                            ) {
                                return Err(format!(
                                    "wasm subset: structural equality on {left_ty} is not supported yet"
                                ));
                            }
                            let a = self.fresh("i32");
                            self.expr(left)?;
                            self.line(&format!("local.set ${a}"));
                            let b = self.fresh("i32");
                            self.expr(right)?;
                            self.line(&format!("local.set ${b}"));
                            // Both none, or both some with equal inners.
                            self.line(&format!("local.get ${a}"));
                            self.line("i32.eqz");
                            self.line(&format!("local.get ${b}"));
                            self.line("i32.eqz");
                            self.line("i32.and");
                            self.line("if (result i32)");
                            self.depth += 1;
                            self.line("i32.const 1");
                            self.depth -= 1;
                            self.line("else");
                            self.depth += 1;
                            self.line(&format!("local.get ${a}"));
                            self.line("i32.eqz");
                            self.line(&format!("local.get ${b}"));
                            self.line("i32.eqz");
                            self.line("i32.or");
                            self.line("if (result i32)");
                            self.depth += 1;
                            self.line("i32.const 0");
                            self.depth -= 1;
                            self.line("else");
                            self.depth += 1;
                            self.line(&format!("local.get ${a}"));
                            self.line(load_instr(&inner));
                            self.line(&format!("local.get ${b}"));
                            self.line(load_instr(&inner));
                            match inner {
                                Type::Str => self.line("call $str_eq"),
                                Type::Int => self.line("i64.eq"),
                                Type::Float => self.line("f64.eq"),
                                _ => self.line("i32.eq"),
                            }
                            self.depth -= 1;
                            self.line("end");
                            self.depth -= 1;
                            self.line("end");
                        }
                        other => {
                            return Err(format!(
                                "wasm subset: structural equality on {other} is not supported yet"
                            ));
                        }
                    }
                    if op == "!=" {
                        self.line("i32.eqz");
                    }
                    return Ok(());
                }
                if matches!(op.as_str(), "<" | "<=" | ">" | ">=") {
                    let prefix = match &left_ty {
                        Type::Int => "i64",
                        Type::Float => "f64",
                        other => {
                            return Err(format!(
                                "wasm subset: operator '{op}' on {other} is not supported yet"
                            ));
                        }
                    };
                    self.expr(left)?;
                    self.expr(right)?;
                    let suffix = match op.as_str() {
                        "<" => "lt",
                        "<=" => "le",
                        ">" => "gt",
                        _ => "ge",
                    };
                    if prefix == "i64" {
                        self.line(&format!("i64.{suffix}_s"));
                    } else {
                        self.line(&format!("f64.{suffix}"));
                    }
                    return Ok(());
                }
                if left_ty == Type::Float && op == "%" {
                    self.expr(left)?;
                    let a = self.fresh("f64");
                    self.line(&format!("local.set ${a}"));
                    self.expr(right)?;
                    let b = self.fresh("f64");
                    self.line(&format!("local.set ${b}"));
                    self.float_rem(&a, &b);
                    return Ok(());
                }
                self.expr(left)?;
                self.expr(right)?;
                self.binary_instr(&left_ty, op)?;
            }
            ExprKind::Choose(cond, yes, no) => {
                let ty = self.infer(e)?;
                let result = wat_type(&ty, self.ctx)?;
                if result.is_empty() {
                    return Err("wasm subset: ternary with a void branch".into());
                }
                self.expr(cond)?;
                self.line(&format!("if (result {result})"));
                self.depth += 1;
                self.expr_expected(yes, &ty)?;
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.expr_expected(no, &ty)?;
                self.depth -= 1;
                self.line("end");
            }
            ExprKind::Array(items) => {
                // Every supported array shares the layout: a length
                // prefix then one 8-byte slot per element (an i64,
                // an f64, or an i32 pointer/index in the low half
                // of the slot). An empty
                // literal reaches here only with an expected type
                // (annotated let, parameter, return, record field),
                // which expr_expected has already checked.
                let mut elem_ty: Option<Type> = None;
                for item in items {
                    let ty = self.infer(item)?;
                    if !is_array_elem(&ty, self.ctx) {
                        return Err(format!(
                            "wasm subset: array of {ty} is not supported yet (only [int], [str], [float], and [bool] scalar arrays, plus [Record] and [Enum])"
                        ));
                    }
                    match &elem_ty {
                        None => elem_ty = Some(ty),
                        Some(first) if *first != ty => {
                            return Err(format!(
                                "wasm subset: array mixes {first} and {ty} elements"
                            ));
                        }
                        _ => {}
                    }
                }
                let store = store_instr(elem_ty.as_ref().unwrap_or(&Type::Int));
                let tmp = self.fresh("i32");
                self.line(&format!("i32.const {}", items.len()));
                self.line("call $arr_alloc");
                self.line(&format!("local.set ${tmp}"));
                for (i, item) in items.iter().enumerate() {
                    self.line(&format!("local.get ${tmp}"));
                    self.line(&format!("i32.const {}", 4 + i * 8));
                    self.line("i32.add");
                    self.expr(item)?;
                    self.line(store);
                }
                self.line(&format!("local.get ${tmp}"));
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    if self.infer(key)? != Type::Str {
                        return Err(
                            "wasm subset: map keys must be str in the wasm subset".into(),
                        );
                    }
                    let value_ty = self.infer(value)?;
                    if value_ty != Type::Int {
                        return Err(format!(
                            "wasm subset: map of {value_ty} is not supported yet (only {{str: int}})"
                        ));
                    }
                }
                let tmp = self.fresh("i32");
                self.line(&format!("i32.const {}", entries.len().max(4)));
                self.line("call $map_new");
                self.line(&format!("local.set ${tmp}"));
                for (key, value) in entries {
                    self.line(&format!("local.get ${tmp}"));
                    self.expr(key)?;
                    self.expr(value)?;
                    self.line("call $map_set");
                    self.line("drop");
                }
                self.line(&format!("local.get ${tmp}"));
            }
            ExprKind::Record(name, given) => {
                let decl = *self.ctx.records.get(name.as_str()).ok_or_else(|| {
                    format!("wasm subset: unknown record '{name}'")
                })?;
                for (field, _) in given {
                    if !decl.fields.iter().any(|(fname, _)| fname == field) {
                        return Err(format!(
                            "wasm subset: record {name} has no field '{field}'"
                        ));
                    }
                    if given.iter().filter(|(f, _)| f == field).count() > 1 {
                        return Err(format!(
                            "wasm subset: record {name} field '{field}' given twice"
                        ));
                    }
                }
                let tmp = self.fresh("i32");
                self.line(&format!("i32.const {}", decl.fields.len() * 8));
                self.line("call $alloc");
                self.line(&format!("local.set ${tmp}"));
                for (i, (field, field_ty)) in decl.fields.iter().enumerate() {
                    let value = given
                        .iter()
                        .find(|(fname, _)| fname == field)
                        .map(|(_, value)| value)
                        .or_else(|| decl.defaults.get(i).and_then(|d| d.as_ref()));
                    let Some(value) = value else {
                        return Err(format!(
                            "wasm subset: record {name} literal is missing field '{field}'"
                        ));
                    };
                    self.line(&format!("local.get ${tmp}"));
                    self.line(&format!("i32.const {}", i * 8));
                    self.line("i32.add");
                    self.expr_expected(value, field_ty)?;
                    self.line(store_instr(field_ty));
                }
                self.line(&format!("local.get ${tmp}"));
            }
            ExprKind::Field(base, field) => {
                // `Status.Done`: an enum variant index.
                if let ExprKind::Var(name) = &base.kind {
                    if !self.locals.contains_key(name) {
                        if let Some(decl) = self.ctx.enums.get(name.as_str()) {
                            let index = decl
                                .variants
                                .iter()
                                .position(|v| v == field)
                                .ok_or_else(|| {
                                    format!(
                                        "wasm subset: enum {name} has no variant '{field}'"
                                    )
                                })?;
                            self.line(&format!("i32.const {index}"));
                            return Ok(());
                        }
                    }
                }
                let base_ty = self.infer(base)?;
                let Type::Record(name) = &base_ty else {
                    return Err(format!(
                        "wasm subset: field '{field}' on {base_ty} is not supported yet"
                    ));
                };
                let decl = self.ctx.records[name.as_str()];
                let (index, field_ty) = decl
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (fname, _))| fname == field)
                    .map(|(i, (_, ty))| (i, self.ctx.norm(ty)))
                    .ok_or_else(|| {
                        format!("wasm subset: record {name} has no field '{field}'")
                    })?;
                let tmp = self.fresh("i32");
                self.expr(base)?;
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line(&format!("i32.const {}", index * 8));
                self.line("i32.add");
                self.line(load_instr(&field_ty));
            }
            ExprKind::OptField(base, field) => {
                let result_ty = self.infer(e)?;
                let base_ty = self.infer(base)?;
                let Type::Optional(inner) = &base_ty else {
                    return Err(format!(
                        "wasm subset: '?.{field}' needs an optional record, got {base_ty}"
                    ));
                };
                let Type::Record(name) = &**inner else {
                    return Err(format!(
                        "wasm subset: '?.{field}' needs an optional record, got {base_ty}"
                    ));
                };
                let decl = self.ctx.records[name.as_str()];
                let (index, field_ty) = decl
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (fname, _))| fname == field)
                    .map(|(i, (_, ty))| (i, self.ctx.norm(ty)))
                    .ok_or_else(|| {
                        format!("wasm subset: record {name} has no field '{field}'")
                    })?;
                let tmp = self.fresh("i32");
                self.expr(base)?;
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.eqz");
                self.line("if (result i32)");
                self.depth += 1;
                self.line("i32.const 0");
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                // The cell holds the record pointer.
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.load");
                self.line(&format!("i32.const {}", index * 8));
                self.line("i32.add");
                self.line(load_instr(&field_ty));
                if result_ty != field_ty {
                    self.box_value(&field_ty)?;
                }
                self.depth -= 1;
                self.line("end");
            }
            ExprKind::NoneLit => {
                return Err(
                    "wasm subset: none needs an optional type context, as in let x: int? = none"
                        .into(),
                );
            }
            ExprKind::Index(base, index) => {
                let base_ty = self.infer(base)?;
                match &base_ty {
                    Type::Array(inner) if is_array_elem(inner, self.ctx) => {
                        let inner = (**inner).clone();
                        if self.infer(index)? != Type::Int {
                            return Err(
                                "wasm subset: array index must be int".into(),
                            );
                        }
                        self.expr(base)?;
                        self.expr(index)?;
                        self.line("i32.wrap_i64");
                        self.line("i32.const 8");
                        self.line("i32.mul");
                        self.line("i32.add");
                        self.line("i32.const 4");
                        self.line("i32.add");
                        self.line(load_instr(&inner));
                    }
                    Type::Map(value) if **value == Type::Int => {
                        if self.infer(index)? != Type::Str {
                            return Err(
                                "wasm subset: map index must be str in the wasm subset"
                                    .into(),
                            );
                        }
                        self.expr(base)?;
                        self.expr(index)?;
                        self.line("call $map_get");
                    }
                    other => {
                        return Err(format!(
                            "wasm subset: indexing {other} is not supported yet"
                        ));
                    }
                }
            }
            ExprKind::Str(text) => {
                let addr = self.next_addr;
                self.next_addr += 4 + text.len() as i32;
                self.literals.push((addr, text.clone()));
                self.line(&format!("i32.const {addr}"));
            }
            ExprKind::Call(name, args) => self.call(name, args)?,
            ExprKind::MethodCall(base, method, args, optional) => {
                let base_ty = self.infer(base)?;
                let record_ty = if *optional {
                    match &base_ty {
                        Type::Optional(inner) => (**inner).clone(),
                        other => {
                            return Err(format!(
                                "wasm subset: '?.{method}()' needs an optional record, got {other}"
                            ));
                        }
                    }
                } else {
                    base_ty.clone()
                };
                let Type::Record(record) = &record_ty else {
                    return Err(format!(
                        "wasm subset: method '{method}' on {base_ty} is not supported yet"
                    ));
                };
                let full = format!("{record}.{method}");
                let function = *self.ctx.functions.get(full.as_str()).ok_or_else(|| {
                    format!("wasm subset: record {record} has no method '{method}'")
                })?;
                if !*optional {
                    self.expr(base)?;
                    self.call_args(function, args, 1)?;
                    self.line(&format!("call ${full}"));
                    return Ok(());
                }
                // `u?.greet()`: none stays none, the method runs
                // only on a present record, and a plain return
                // value is boxed into the optional result.
                let ret = self.ctx.ret_of(function, 0);
                let tmp = self.fresh("i32");
                self.expr(base)?;
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.eqz");
                if ret == Type::Void {
                    self.line("if");
                    self.depth += 1;
                    self.line("else");
                    self.depth += 1;
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.load");
                    self.call_args(function, args, 1)?;
                    self.line(&format!("call ${full}"));
                    self.depth -= 1;
                    self.line("end");
                } else {
                    self.line("if (result i32)");
                    self.depth += 1;
                    self.line("i32.const 0");
                    self.depth -= 1;
                    self.line("else");
                    self.depth += 1;
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.load");
                    self.call_args(function, args, 1)?;
                    self.line(&format!("call ${full}"));
                    if !matches!(ret, Type::Optional(_)) {
                        self.box_value(&ret)?;
                    }
                    self.depth -= 1;
                    self.line("end");
                }
            }
            other => {
                let _ = other;
                return Err(format!(
                    "wasm subset: {} is not supported yet",
                    kind_name(e)
                ));
            }
        }
        Ok(())
    }

    /// Emit call arguments, filling omitted trailing parameters
    /// from their defaults. `skip` counts parameters already on
    /// the stack (the method receiver).
    fn call_args(
        &mut self,
        function: &Function,
        args: &[Expr],
        skip: usize,
    ) -> Result<(), String> {
        let params = function.args.len() - skip;
        if args.len() > params {
            return Err(format!(
                "wasm subset: call to '{}' with {} arguments, expected at most {params}",
                function.name,
                args.len()
            ));
        }
        for (i, arg) in args.iter().enumerate() {
            let param_ty = function.args[skip + i].1.clone();
            self.expr_expected(arg, &param_ty)?;
        }
        for i in args.len()..params {
            match function.defaults.get(skip + i).and_then(|d| d.as_ref()) {
                Some(default) => {
                    let default = default.clone();
                    let param_ty = function.args[skip + i].1.clone();
                    self.expr_expected(&default, &param_ty)?;
                }
                None => {
                    return Err(format!(
                        "wasm subset: call to '{}' is missing argument '{}'",
                        function.name,
                        function.args[skip + i].0
                    ));
                }
            }
        }
        Ok(())
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<(), String> {
        match name {
            "print" => {
                for arg in args {
                    match self.infer(arg)? {
                        Type::Str => {
                            let tmp = self.fresh("i32");
                            self.expr(arg)?;
                            self.line(&format!("local.tee ${tmp}"));
                            self.line("i32.const 4");
                            self.line("i32.add");
                            self.line(&format!("local.get ${tmp}"));
                            self.line("call $str_len");
                            self.line("call $print_str");
                        }
                        Type::Float => {
                            self.expr(arg)?;
                            self.line("call $print_f64");
                        }
                        Type::Int => {
                            self.expr(arg)?;
                            self.line("call $print_i64");
                        }
                        Type::Bool => {
                            self.expr(arg)?;
                            self.line("i64.extend_i32_u");
                            self.line("call $print_i64");
                        }
                        ty @ (Type::Enum(_) | Type::Optional(_) | Type::Result(..)) => {
                            self.expr(arg)?;
                            self.str_of_value(&ty).map_err(|_| {
                                format!(
                                    "wasm subset: print of {ty} is not supported yet"
                                )
                            })?;
                            let tmp = self.fresh("i32");
                            self.line(&format!("local.tee ${tmp}"));
                            self.line("i32.const 4");
                            self.line("i32.add");
                            self.line(&format!("local.get ${tmp}"));
                            self.line("call $str_len");
                            self.line("call $print_str");
                        }
                        other => {
                            return Err(format!(
                                "wasm subset: print of {other} is not supported yet"
                            ));
                        }
                    }
                }
            }
            "len" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                match &ty {
                    Type::Str | Type::Array(_) => {
                        self.expr(&args[0])?;
                        self.line("call $str_len");
                    }
                    Type::Map(_) => {
                        self.expr(&args[0])?;
                        self.line("call $map_len");
                    }
                    Type::Optional(_) => {
                        self.expr(&args[0])?;
                        self.line("i32.const 0");
                        self.line("i32.ne");
                    }
                    other => {
                        return Err(format!(
                            "wasm subset: len of {other} is not supported yet"
                        ));
                    }
                }
                self.line("i64.extend_i32_u");
            }
            "sum" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                let helper = match &ty {
                    Type::Array(inner) if **inner == Type::Int => "$arr_sum",
                    Type::Array(inner) if **inner == Type::Float => {
                        "$arr_sum_f64"
                    }
                    _ => {
                        return Err(format!(
                            "wasm subset: sum of {ty} is not supported yet (only [int] and [float])"
                        ));
                    }
                };
                self.expr(&args[0])?;
                self.line(&format!("call {helper}"));
            }
            "float" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                self.expr(&args[0])?;
                match ty {
                    Type::Int => self.line("f64.convert_i64_s"),
                    Type::Bool => self.line("f64.convert_i32_u"),
                    Type::Float => {}
                    other => {
                        return Err(format!(
                            "wasm subset: float({other}) conversion is not supported yet"
                        ));
                    }
                }
            }
            "int" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                self.expr(&args[0])?;
                match ty {
                    Type::Float => self.line("i64.trunc_f64_s"),
                    Type::Bool => self.line("i64.extend_i32_u"),
                    // int(enum) is the variant index.
                    Type::Enum(_) => self.line("i64.extend_i32_u"),
                    Type::Int => {}
                    other => {
                        return Err(format!(
                            "wasm subset: int({other}) conversion is not supported yet"
                        ));
                    }
                }
            }
            "bool" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                self.expr(&args[0])?;
                match ty {
                    Type::Int => {
                        self.line("i64.const 0");
                        self.line("i64.ne");
                    }
                    Type::Float => {
                        self.line("f64.const 0");
                        self.line("f64.ne");
                    }
                    Type::Bool => {}
                    other => {
                        return Err(format!(
                            "wasm subset: bool({other}) conversion is not supported yet"
                        ));
                    }
                }
            }
            "str" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                self.expr(&args[0])?;
                self.str_of_value(&ty)?;
            }
            "abs" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                match ty {
                    Type::Float => {
                        self.expr(&args[0])?;
                        self.line("f64.abs");
                    }
                    Type::Int => {
                        let tmp = self.fresh("i64");
                        self.expr(&args[0])?;
                        self.line(&format!("local.tee ${tmp}"));
                        self.line("i64.const 0");
                        self.line("i64.lt_s");
                        self.line("if (result i64)");
                        self.depth += 1;
                        self.line("i64.const 0");
                        self.line(&format!("local.get ${tmp}"));
                        self.line("i64.sub");
                        self.depth -= 1;
                        self.line("else");
                        self.depth += 1;
                        self.line(&format!("local.get ${tmp}"));
                        self.depth -= 1;
                        self.line("end");
                    }
                    other => {
                        return Err(format!(
                            "wasm subset: abs of {other} is not supported yet"
                        ));
                    }
                }
            }
            "min" | "max" if args.len() == 2 => {
                let ty = self.infer(&args[0])?;
                if ty != self.infer(&args[1])? {
                    return Err(format!(
                        "wasm subset: {name} needs two arguments of the same type"
                    ));
                }
                match ty {
                    Type::Float => {
                        self.expr(&args[0])?;
                        self.expr(&args[1])?;
                        self.line(if name == "min" { "f64.min" } else { "f64.max" });
                    }
                    Type::Int => {
                        let a = self.fresh("i64");
                        self.expr(&args[0])?;
                        self.line(&format!("local.set ${a}"));
                        let b = self.fresh("i64");
                        self.expr(&args[1])?;
                        self.line(&format!("local.set ${b}"));
                        self.line(&format!("local.get ${a}"));
                        self.line(&format!("local.get ${b}"));
                        self.line(if name == "min" { "i64.lt_s" } else { "i64.gt_s" });
                        self.line("if (result i64)");
                        self.depth += 1;
                        self.line(&format!("local.get ${a}"));
                        self.depth -= 1;
                        self.line("else");
                        self.depth += 1;
                        self.line(&format!("local.get ${b}"));
                        self.depth -= 1;
                        self.line("end");
                    }
                    other => {
                        return Err(format!(
                            "wasm subset: {name} of {other} is not supported yet"
                        ));
                    }
                }
            }
            "sqrt" | "floor" | "ceil" | "trunc" if args.len() == 1 => {
                if self.infer(&args[0])? != Type::Float {
                    return Err(format!(
                        "wasm subset: {name} needs a float argument"
                    ));
                }
                self.expr(&args[0])?;
                self.line(&format!("f64.{name}"));
            }
            "is_none" if args.len() == 1 => {
                let ty = self.infer(&args[0])?;
                match &ty {
                    Type::Optional(_) => {
                        self.expr(&args[0])?;
                        self.line("i32.eqz");
                    }
                    Type::Result(..) => {
                        self.expr(&args[0])?;
                        self.line("i32.load");
                    }
                    other => {
                        return Err(format!(
                            "wasm subset: is_none of {other} is not supported yet"
                        ));
                    }
                }
            }
            "unwrap_or" if args.len() == 2 => {
                let ty = self.infer(&args[0])?;
                let inner = match &ty {
                    Type::Optional(inner) | Type::Result(inner, _) => (**inner).clone(),
                    other => {
                        return Err(format!(
                            "wasm subset: unwrap_or needs an optional or result, got {other}"
                        ));
                    }
                };
                let tmp = self.fresh("i32");
                self.expr(&args[0])?;
                self.line(&format!("local.set ${tmp}"));
                let missing = if matches!(ty, Type::Optional(_)) {
                    self.line(&format!("local.get ${tmp}"));
                    "i32.eqz"
                } else {
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.load");
                    "i32.const 1"
                };
                if missing == "i32.const 1" {
                    self.line("i32.const 1");
                    self.line("i32.eq");
                } else {
                    self.line(missing);
                }
                self.line(&format!(
                    "if (result {})",
                    wat_type(&inner, self.ctx)?
                ));
                self.depth += 1;
                self.expr_expected(&args[1], &inner)?;
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.line(&format!("local.get ${tmp}"));
                if matches!(ty, Type::Result(..)) {
                    self.line("i32.const 8");
                    self.line("i32.add");
                }
                self.line(load_instr(&inner));
                self.depth -= 1;
                self.line("end");
            }
            "append" if args.len() == 2 => {
                // append(xs, v) is a fresh array with v at the
                // end; the original is unchanged, as natively.
                // The helper copies whole 8-byte slots, so the
                // value travels as its i64 bit pattern.
                let ty = self.infer(&args[0]).unwrap_or_else(|_| {
                    // append([], v): element type from the value.
                    match self.infer(&args[1]) {
                        Ok(elem) => Type::Array(Box::new(elem)),
                        Err(_) => Type::Array(Box::new(Type::Int)),
                    }
                });
                let Type::Array(inner) = &ty else {
                    return Err(format!(
                        "wasm subset: append on {ty} is not supported yet (only arrays)"
                    ));
                };
                if !is_array_elem(inner, self.ctx) {
                    return Err(format!(
                        "wasm subset: append into {ty} is not supported yet (only [int], [str], [float], and [bool] scalar arrays, plus [Record] and [Enum])"
                    ));
                }
                let inner = (**inner).clone();
                self.expr(&args[0])?;
                self.expr_expected(&args[1], &inner)?;
                match inner {
                    Type::Int => {}
                    Type::Float => self.line("i64.reinterpret_f64"),
                    _ => self.line("i64.extend_i32_u"),
                }
                self.line("call $arr_append");
            }
            "map_has" if args.len() == 2 => {
                self.expr(&args[0])?;
                self.expr(&args[1])?;
                self.line("call $map_has");
            }
            "map_get" if args.len() == 3 => {
                self.expr(&args[0])?;
                self.expr(&args[1])?;
                self.expr(&args[2])?;
                self.line("call $map_get_or");
            }
            "map_del" if args.len() == 2 => {
                self.expr(&args[0])?;
                self.expr(&args[1])?;
                self.line("call $map_del");
            }
            "map_clear" if args.len() == 1 => {
                self.expr(&args[0])?;
                self.line("call $map_clear");
            }
            "map_values" if args.len() == 1 => {
                self.expr(&args[0])?;
                self.line("call $map_values");
            }
            "map_merge" if args.len() == 2 => {
                self.expr(&args[0])?;
                self.expr(&args[1])?;
                self.line("call $map_merge");
            }
            _ => {
                let Some(function) = self.ctx.functions.get(name).copied() else {
                    return Err(format!(
                        "wasm subset: call to '{name}' (only user functions and the supported builtins)"
                    ));
                };
                self.call_args(function, args, 0)?;
                self.line(&format!("call ${name}"));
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

    fn loop_labels(&mut self) -> (String, String) {
        let seq = self.loop_seq;
        self.loop_seq += 1;
        (format!("end_{seq}"), format!("loop_{seq}"))
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        match &stmt.kind {
            StmtKind::Let(name, annotation, value) => {
                let ty = match annotation {
                    Some(ty) => self.ctx.norm(ty),
                    None => self.infer(value)?,
                };
                wat_type(&ty, self.ctx)?;
                self.expr_expected(value, &ty)?;
                self.locals.insert(name.clone(), ty);
                self.line(&format!("local.set ${name}"));
            }
            StmtKind::Assign(target, op, value) => match &target.kind {
                ExprKind::Var(name) => {
                    let ty = self.locals.get(name).cloned().ok_or_else(|| {
                        format!("wasm subset: unknown variable '{name}'")
                    })?;
                    if let Some(op) = op {
                        self.line(&format!("local.get ${name}"));
                        self.compound(&ty, op, value)?;
                    } else {
                        self.expr_expected(value, &ty)?;
                    }
                    self.line(&format!("local.set ${name}"));
                }
                ExprKind::Field(base, field) => {
                    let base_ty = self.infer(base)?;
                    let Type::Record(record) = &base_ty else {
                        return Err(format!(
                            "wasm subset: field assignment on {base_ty} is not supported yet"
                        ));
                    };
                    let decl = self.ctx.records[record.as_str()];
                    let (index, field_ty) = decl
                        .fields
                        .iter()
                        .enumerate()
                        .find(|(_, (fname, _))| fname == field)
                        .map(|(i, (_, ty))| (i, self.ctx.norm(ty)))
                        .ok_or_else(|| {
                            format!(
                                "wasm subset: record {record} has no field '{field}'"
                            )
                        })?;
                    let tmp = self.fresh("i32");
                    self.expr(base)?;
                    self.line(&format!("local.set ${tmp}"));
                    let value_tmp = self.fresh(wat_type(&field_ty, self.ctx)?);
                    if let Some(op) = op {
                        self.line(&format!("local.get ${tmp}"));
                        self.line(&format!("i32.const {}", index * 8));
                        self.line("i32.add");
                        self.line(load_instr(&field_ty));
                        self.compound(&field_ty, op, value)?;
                    } else {
                        self.expr_expected(value, &field_ty)?;
                    }
                    self.line(&format!("local.set ${value_tmp}"));
                    self.line(&format!("local.get ${tmp}"));
                    self.line(&format!("i32.const {}", index * 8));
                    self.line("i32.add");
                    self.line(&format!("local.get ${value_tmp}"));
                    self.line(store_instr(&field_ty));
                }
                ExprKind::Index(base, key) => {
                    let base_ty = self.infer(base)?;
                    if base_ty != Type::Map(Box::new(Type::Int)) {
                        return Err(format!(
                            "wasm subset: assignment into {base_ty} is not supported yet (only {{str: int}} entries)"
                        ));
                    }
                    let tmp_map = self.fresh("i32");
                    self.expr(base)?;
                    self.line(&format!("local.set ${tmp_map}"));
                    let tmp_key = self.fresh("i32");
                    self.expr(key)?;
                    self.line(&format!("local.set ${tmp_key}"));
                    let value_tmp = self.fresh("i64");
                    if let Some(op) = op {
                        self.line(&format!("local.get ${tmp_map}"));
                        self.line(&format!("local.get ${tmp_key}"));
                        self.line("call $map_get");
                        self.compound(&Type::Int, op, value)?;
                    } else {
                        self.expr(value)?;
                    }
                    self.line(&format!("local.set ${value_tmp}"));
                    self.line(&format!("local.get ${tmp_map}"));
                    self.line(&format!("local.get ${tmp_key}"));
                    self.line(&format!("local.get ${value_tmp}"));
                    self.line("call $map_set");
                    self.line("drop");
                }
                _ => {
                    return Err(
                        "wasm subset: assignment target must be a variable, record field, or map entry"
                            .into(),
                    );
                }
            },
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
                let (end, lp) = self.loop_labels();
                self.line(&format!("block ${end}"));
                self.depth += 1;
                self.line(&format!("loop ${lp}"));
                self.depth += 1;
                self.expr(cond)?;
                self.line("i32.eqz");
                self.line(&format!("br_if ${end}"));
                self.loops.push((end.clone(), lp.clone()));
                self.block(body)?;
                self.loops.pop();
                self.line(&format!("br ${lp}"));
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
            }
            StmtKind::For(name, source, body) => {
                self.for_loop(name, None, source, body)?;
            }
            StmtKind::ForPair(first, second, source, body) => {
                self.for_loop(first, Some(second), source, body)?;
            }
            StmtKind::Break => match self.loops.last() {
                Some((end, _)) => {
                    let end = end.clone();
                    self.line(&format!("br ${end}"));
                }
                None => return Err("wasm subset: break outside a loop".into()),
            },
            StmtKind::Continue => match self.loops.last() {
                Some((_, lp)) => {
                    let lp = lp.clone();
                    self.line(&format!("br ${lp}"));
                }
                None => return Err("wasm subset: continue outside a loop".into()),
            },
            StmtKind::Return(value) => {
                match value {
                    Some(value) => {
                        let ret = self.ret.clone();
                        if ret == Type::Void {
                            let value_ty = self.infer(value).unwrap_or(Type::Void);
                            self.expr(value)?;
                            if value_ty != Type::Void {
                                self.line("drop");
                            }
                        } else {
                            self.expr_expected(value, &ret)?;
                        }
                    }
                    None if self.ret != Type::Void => {
                        self.line(match self.ret {
                            Type::Float => "f64.const 0",
                            Type::Int => "i64.const 0",
                            _ => "i32.const 0",
                        });
                    }
                    None => {}
                }
                self.line("return");
            }
            StmtKind::Expr(value) => {
                let ty = self.infer(value).unwrap_or(Type::Void);
                self.expr(value)?;
                if ty != Type::Void {
                    self.line("drop");
                }
            }
            StmtKind::Match(subject, cases, otherwise) => {
                let ty = self.infer(subject)?;
                if !matches!(
                    ty,
                    Type::Int | Type::Float | Type::Bool | Type::Str | Type::Enum(_)
                ) {
                    return Err(format!(
                        "wasm subset: match on {ty} is not supported yet"
                    ));
                }
                // The subject is evaluated once, then compared
                // against each case in order.
                let tmp = self.fresh(wat_type(&ty, self.ctx)?);
                self.expr(subject)?;
                self.line(&format!("local.set ${tmp}"));
                self.match_chain(&tmp, &ty, cases, otherwise)?;
            }
            StmtKind::IfLet(name, source, yes, no, is_ok) => {
                let source_ty = self.infer(source)?;
                let inner = if *is_ok {
                    let Type::Result(ok, _) = &source_ty else {
                        return Err(format!(
                            "wasm subset: if ok needs a result, got {source_ty}"
                        ));
                    };
                    (**ok).clone()
                } else {
                    let Type::Optional(inner) = &source_ty else {
                        return Err(format!(
                            "wasm subset: if let needs an optional, got {source_ty}"
                        ));
                    };
                    (**inner).clone()
                };
                wat_type(&inner, self.ctx)?;
                let tmp = self.fresh("i32");
                self.expr(source)?;
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                if *is_ok {
                    self.line("i32.load");
                    self.line("i32.eqz");
                }
                self.line("if");
                self.depth += 1;
                self.line(&format!("local.get ${tmp}"));
                if *is_ok {
                    self.line("i32.const 8");
                    self.line("i32.add");
                }
                self.line(load_instr(&inner));
                self.locals.insert(name.clone(), inner);
                self.line(&format!("local.set ${name}"));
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
            StmtKind::Provide(_, body) => self.block(body)?,
            other => {
                let name = match other {
                    StmtKind::Match(_, _, _) => "match",
                    StmtKind::LetPattern(_, _, _) => "destructuring let",
                    StmtKind::IfLet(_, _, _, _, _) => "if let",
                    StmtKind::Throw(_) => "throw",
                    StmtKind::TryCatch(_, _, _, _, _) => "try/catch",
                    _ => "statement",
                };
                return Err(format!(
                    "wasm subset: {name} is not supported yet"
                ));
            }
        }
        Ok(())
    }

    /// Emit the case chain of a match whose subject is already in
    /// `tmp`: compare, run the first matching body, else fall
    /// through to `otherwise` (which may be empty).
    fn match_chain(
        &mut self,
        tmp: &str,
        ty: &Type,
        cases: &[(Expr, Vec<Stmt>)],
        otherwise: &[Stmt],
    ) -> Result<(), String> {
        let Some(((pattern, body), rest)) = cases.split_first() else {
            return self.block(otherwise);
        };
        let pattern_ty = self.infer(pattern)?;
        if pattern_ty != *ty {
            return Err(format!(
                "wasm subset: match case is {pattern_ty}, subject is {ty}"
            ));
        }
        self.line(&format!("local.get ${tmp}"));
        self.expr(pattern)?;
        match ty {
            Type::Str => self.line("call $str_eq"),
            Type::Int => self.line("i64.eq"),
            Type::Float => self.line("f64.eq"),
            _ => self.line("i32.eq"),
        }
        self.line("if");
        self.depth += 1;
        self.block(body)?;
        self.depth -= 1;
        if !rest.is_empty() || !otherwise.is_empty() {
            self.line("else");
            self.depth += 1;
            self.match_chain(tmp, ty, rest, otherwise)?;
            self.depth -= 1;
        }
        self.line("end");
        Ok(())
    }

    fn for_loop(
        &mut self,
        name: &str,
        second: Option<&String>,
        source: &Expr,
        body: &[Stmt],
    ) -> Result<(), String> {
        // for i in range(end) / range(start, end)
        if let ExprKind::Call(callee, args) = &source.kind {
            if callee == "range" {
                if second.is_some() {
                    return Err(
                        "wasm subset: for-pair over range(...) is not supported yet"
                            .into(),
                    );
                }
                if args.is_empty() || args.len() > 2 {
                    return Err(
                        "wasm subset: for needs range(end) or range(start, end)"
                            .into(),
                    );
                }
                self.locals.insert(name.to_string(), Type::Int);
                if args.len() == 2 {
                    self.expr(&args[0])?;
                } else {
                    self.line("i64.const 0");
                }
                self.line(&format!("local.set ${name}"));
                let (end, lp) = self.loop_labels();
                self.line(&format!("block ${end}"));
                self.depth += 1;
                self.line(&format!("loop ${lp}"));
                self.depth += 1;
                self.line(&format!("local.get ${name}"));
                self.expr(args.last().unwrap())?;
                self.line("i64.ge_s");
                self.line(&format!("br_if ${end}"));
                self.loops.push((end.clone(), lp.clone()));
                self.block(body)?;
                self.loops.pop();
                self.line(&format!("local.get ${name}"));
                self.line("i64.const 1");
                self.line("i64.add");
                self.line(&format!("local.set ${name}"));
                self.line(&format!("br ${lp}"));
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
                return Ok(());
            }
        }
        let source_ty = self.infer(source)?;
        let is_map = source_ty == Type::Map(Box::new(Type::Int));
        // The element type of an array source; a map iterates its
        // str keys from a snapshot instead (4-byte slots there,
        // 8-byte slots in a real array).
        let array_elem = match &source_ty {
            Type::Array(inner) if is_array_elem(inner, self.ctx) => {
                Some((**inner).clone())
            }
            _ => None,
        };
        if !is_map && array_elem.is_none() {
            return Err(format!(
                "wasm subset: for over {source_ty} is not supported yet (only range, [int], [str], [float], [bool], [Record], [Enum], and {{str: int}})"
            ));
        }
        let tmp = self.fresh("i32");
        self.expr(source)?;
        if is_map {
            // Native `for k in m` iterates a snapshot of the keys.
            self.line("call $map_keys_snapshot");
        }
        self.line(&format!("local.set ${tmp}"));
        let idx = format!("idx_{name}");
        self.line("i64.const 0");
        self.line(&format!("local.set ${idx}"));
        // Loop variables: a single name gets the element (the key
        // for a map); a pair gets index + element, as natively.
        let elem_ty = match &array_elem {
            Some(ty) => ty.clone(),
            None => Type::Str,
        };
        match second {
            None => {
                self.locals.insert(name.to_string(), elem_ty.clone());
            }
            Some(elem_name) => {
                self.locals.insert(name.to_string(), Type::Int);
                self.locals.insert(elem_name.clone(), elem_ty.clone());
            }
        }
        let (end, lp) = self.loop_labels();
        self.line(&format!("block ${end}"));
        self.depth += 1;
        self.line(&format!("loop ${lp}"));
        self.depth += 1;
        self.line(&format!("local.get ${idx}"));
        self.line(&format!("local.get ${tmp}"));
        self.line("call $str_len");
        self.line("i64.extend_i32_u");
        self.line("i64.ge_s");
        self.line(&format!("br_if ${end}"));
        if is_map {
            if second.is_some() {
                self.line(&format!("local.get ${idx}"));
                self.line(&format!("local.set ${name}"));
            }
            let key_name = second.map(|s| s.as_str()).unwrap_or(name);
            self.line(&format!("local.get ${tmp}"));
            self.line(&format!("local.get ${idx}"));
            self.line("i32.wrap_i64");
            self.line("i32.const 4");
            self.line("i32.mul");
            self.line("i32.add");
            self.line("i32.const 4");
            self.line("i32.add");
            self.line("i32.load");
            self.line(&format!("local.set ${key_name}"));
        } else {
            if second.is_some() {
                self.line(&format!("local.get ${idx}"));
                self.line(&format!("local.set ${name}"));
            }
            let elem_name = second.map(|s| s.as_str()).unwrap_or(name);
            self.line(&format!("local.get ${tmp}"));
            self.line(&format!("local.get ${idx}"));
            self.line("i32.wrap_i64");
            self.line("i32.const 8");
            self.line("i32.mul");
            self.line("i32.add");
            self.line("i32.const 4");
            self.line("i32.add");
            self.line(load_instr(&elem_ty));
            self.line(&format!("local.set ${elem_name}"));
        }
        self.loops.push((end.clone(), lp.clone()));
        self.block(body)?;
        self.loops.pop();
        self.line(&format!("local.get ${idx}"));
        self.line("i64.const 1");
        self.line("i64.add");
        self.line(&format!("local.set ${idx}"));
        self.line(&format!("br ${lp}"));
        self.depth -= 1;
        self.line("end");
        self.depth -= 1;
        self.line("end");
        Ok(())
    }
}

/// Collect every local a function body declares, with its type, so
/// the WAT header can declare them all up front. Inference here is
/// best-effort: the emitter itself reports the real error.
fn collect_locals(
    ctx: &Ctx,
    body: &[Stmt],
    locals: &mut HashMap<String, Type>,
    out: &mut Vec<(String, Type)>,
) {
    fn declare(
        name: &str,
        ty: Type,
        locals: &mut HashMap<String, Type>,
        out: &mut Vec<(String, Type)>,
    ) {
        if !out.iter().any(|(n, _)| n == name) {
            out.push((name.to_string(), ty.clone()));
        }
        locals.insert(name.to_string(), ty);
    }
    for stmt in body {
        match &stmt.kind {
            StmtKind::Let(name, annotation, value) => {
                let ty = match annotation {
                    Some(ty) => ctx.norm(ty),
                    None => ctx.infer(value, locals, 0).unwrap_or(Type::Int),
                };
                declare(name, ty, locals, out);
            }
            StmtKind::If(_, yes, no) => {
                collect_locals(ctx, yes, locals, out);
                collect_locals(ctx, no, locals, out);
            }
            StmtKind::While(_, body) | StmtKind::Provide(_, body) => {
                collect_locals(ctx, body, locals, out)
            }
            StmtKind::Match(_, cases, otherwise) => {
                for (_, body) in cases {
                    collect_locals(ctx, body, locals, out);
                }
                collect_locals(ctx, otherwise, locals, out);
            }
            StmtKind::IfLet(name, source, yes, no, is_ok) => {
                if *is_ok {
                    if let Ok(Type::Result(ok, _)) = ctx.infer(source, locals, 0) {
                        declare(name, *ok, locals, out);
                    }
                } else if let Ok(Type::Optional(inner)) =
                    ctx.infer(source, locals, 0)
                {
                    declare(name, *inner, locals, out);
                }
                collect_locals(ctx, yes, locals, out);
                collect_locals(ctx, no, locals, out);
            }
            StmtKind::For(name, source, body) => {
                let source_ty = ctx.infer(source, locals, 0).unwrap_or(Type::Int);
                let var_ty = match &source_ty {
                    Type::Map(_) => Type::Str,
                    Type::Array(inner) => (**inner).clone(),
                    _ => Type::Int,
                };
                declare(name, var_ty, locals, out);
                let idx = format!("idx_{name}");
                declare(&idx, Type::Int, locals, out);
                collect_locals(ctx, body, locals, out);
            }
            StmtKind::ForPair(first, second, source, body) => {
                let source_ty = ctx.infer(source, locals, 0).unwrap_or(Type::Int);
                let second_ty = match &source_ty {
                    Type::Map(_) => Type::Str,
                    Type::Array(inner) => (**inner).clone(),
                    _ => Type::Int,
                };
                declare(first, Type::Int, locals, out);
                declare(second, second_ty, locals, out);
                let idx = format!("idx_{first}");
                declare(&idx, Type::Int, locals, out);
                collect_locals(ctx, body, locals, out);
            }
            _ => {}
        }
    }
}

const WASM_HELPERS: &str = r#"
  (func $alloc (param $n i32) (result i32)
    (local $out i32) (local $need i32) (local $have i32)
    global.get $heap
    i32.const 7
    i32.add
    i32.const -8
    i32.and
    local.set $out
    local.get $out
    local.get $n
    i32.add
    local.set $need
    memory.size
    i32.const 65536
    i32.mul
    local.set $have
    local.get $need
    local.get $have
    i32.gt_u
    if
      local.get $need
      local.get $have
      i32.sub
      i32.const 65535
      i32.add
      i32.const 65536
      i32.div_u
      memory.grow
      drop
    end
    local.get $need
    global.set $heap
    local.get $out)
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
    i32.const 4
    local.get $la
    i32.add
    local.get $lb
    i32.add
    call $alloc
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
  (func $i64_to_str (param $n i64) (result i32)
    (local $out i32) (local $mag i64) (local $tmp i64)
    (local $len i32) (local $neg i32) (local $pos i32)
    i32.const 24
    call $alloc
    local.set $out
    local.get $n
    i64.const 0
    i64.lt_s
    local.set $neg
    local.get $neg
    if (result i64)
      i64.const 0
      local.get $n
      i64.sub
    else
      local.get $n
    end
    local.set $mag
    local.get $mag
    local.set $tmp
    i32.const 1
    local.set $len
    (block $count_done
      (loop $count
        local.get $tmp
        i64.const 10
        i64.lt_u
        br_if $count_done
        local.get $tmp
        i64.const 10
        i64.div_u
        local.set $tmp
        local.get $len
        i32.const 1
        i32.add
        local.set $len
        br $count))
    local.get $out
    local.get $len
    local.get $neg
    i32.add
    i32.store
    local.get $out
    i32.const 4
    i32.add
    local.get $len
    i32.add
    local.get $neg
    i32.add
    local.set $pos
    (block $digits_done
      (loop $digits
        local.get $mag
        i64.eqz
        br_if $digits_done
        local.get $pos
        i32.const 1
        i32.sub
        local.set $pos
        local.get $pos
        i32.const 48
        local.get $mag
        i64.const 10
        i64.rem_u
        i32.wrap_i64
        i32.add
        i32.store8
        local.get $mag
        i64.const 10
        i64.div_u
        local.set $mag
        br $digits))
    local.get $neg
    if
      local.get $out
      i32.const 4
      i32.add
      i32.const 45
      i32.store8
    end
    local.get $n
    i64.eqz
    if
      local.get $out
      i32.const 4
      i32.add
      i32.const 48
      i32.store8
    end
    local.get $out)
  (func $arr_alloc (param $n i32) (result i32)
    (local $out i32)
    i32.const 4
    local.get $n
    i32.const 8
    i32.mul
    i32.add
    call $alloc
    local.set $out
    local.get $out
    local.get $n
    i32.store
    local.get $out)
  (func $arr_append (param $p i32) (param $v i64) (result i32)
    (local $out i32) (local $n i32) (local $i i32)
    local.get $p
    i32.load
    local.set $n
    local.get $n
    i32.const 1
    i32.add
    call $arr_alloc
    local.set $out
    (block $done
      (loop $each
        local.get $i
        local.get $n
        i32.ge_u
        br_if $done
        local.get $out
        i32.const 4
        i32.add
        local.get $i
        i32.const 8
        i32.mul
        i32.add
        local.get $p
        i32.const 4
        i32.add
        local.get $i
        i32.const 8
        i32.mul
        i32.add
        i64.load
        i64.store
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $each))
    local.get $out
    i32.const 4
    i32.add
    local.get $n
    i32.const 8
    i32.mul
    i32.add
    local.get $v
    i64.store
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
  (func $arr_sum_f64 (param $p i32) (result f64)
    (local $i i32) (local $n i32) (local $total f64)
    local.get $p
    i32.load
    local.set $n
    (block $done
      (loop $again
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
        f64.load
        f64.add
        local.set $total
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $again))
    local.get $total)

  (func $map_new (param $cap i32) (result i32)
    (local $entries i32) (local $handle i32)
    i32.const 8
    local.get $cap
    i32.const 16
    i32.mul
    i32.add
    call $alloc
    local.set $entries
    local.get $entries
    i32.const 0
    i32.store
    local.get $entries
    i32.const 4
    i32.add
    local.get $cap
    i32.store
    i32.const 8
    call $alloc
    local.set $handle
    local.get $handle
    local.get $entries
    i32.store
    local.get $handle)
  (func $map_len (param $m i32) (result i32)
    local.get $m
    i32.load
    i32.load)
  (func $map_find (param $m i32) (param $key i32) (result i32)
    (local $entries i32) (local $n i32) (local $i i32)
    local.get $m
    i32.load
    local.set $entries
    local.get $entries
    i32.load
    local.set $n
    (block $done
      (loop $each
        local.get $i
        local.get $n
        i32.ge_u
        br_if $done
        local.get $entries
        i32.const 8
        i32.add
        local.get $i
        i32.const 16
        i32.mul
        i32.add
        i32.load
        local.get $key
        call $str_eq
        if
          local.get $i
          return
        end
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $each))
    i32.const -1)
  (func $map_get (param $m i32) (param $key i32) (result i64)
    (local $idx i32)
    local.get $m
    local.get $key
    call $map_find
    local.set $idx
    local.get $idx
    i32.const -1
    i32.eq
    if
      unreachable
    end
    local.get $m
    i32.load
    i32.const 8
    i32.add
    local.get $idx
    i32.const 16
    i32.mul
    i32.add
    i64.load offset=8)
  (func $map_get_or (param $m i32) (param $key i32) (param $fallback i64) (result i64)
    (local $idx i32)
    local.get $m
    local.get $key
    call $map_find
    local.set $idx
    local.get $idx
    i32.const -1
    i32.eq
    if (result i64)
      local.get $fallback
    else
      local.get $m
      i32.load
      i32.const 8
      i32.add
      local.get $idx
      i32.const 16
      i32.mul
      i32.add
      i64.load offset=8
    end)
  (func $map_has (param $m i32) (param $key i32) (result i32)
    local.get $m
    local.get $key
    call $map_find
    i32.const -1
    i32.ne)
  (func $map_set (param $m i32) (param $key i32) (param $value i64) (result i32)
    (local $entries i32) (local $n i32) (local $cap i32) (local $idx i32)
    (local $newcap i32) (local $new i32) (local $i i32) (local $bytes i32)
    local.get $m
    local.get $key
    call $map_find
    local.set $idx
    local.get $idx
    i32.const -1
    i32.ne
    if
      local.get $m
      i32.load
      i32.const 8
      i32.add
      local.get $idx
      i32.const 16
      i32.mul
      i32.add
      local.get $value
      i64.store offset=8
      local.get $m
      return
    end
    local.get $m
    i32.load
    local.set $entries
    local.get $entries
    i32.load
    local.set $n
    local.get $entries
    i32.load offset=4
    local.set $cap
    local.get $n
    local.get $cap
    i32.eq
    if
      local.get $cap
      i32.eqz
      if (result i32)
        i32.const 4
      else
        local.get $cap
        i32.const 2
        i32.mul
      end
      local.set $newcap
      i32.const 8
      local.get $newcap
      i32.const 16
      i32.mul
      i32.add
      call $alloc
      local.set $new
      i32.const 8
      local.get $n
      i32.const 16
      i32.mul
      i32.add
      local.set $bytes
      (block $copied
        (loop $copy
          local.get $i
          local.get $bytes
          i32.ge_u
          br_if $copied
          local.get $new
          local.get $i
          i32.add
          local.get $entries
          local.get $i
          i32.add
          i32.load
          i32.store
          local.get $i
          i32.const 4
          i32.add
          local.set $i
          br $copy))
      local.get $new
      local.get $newcap
      i32.store offset=4
      local.get $m
      local.get $new
      i32.store
      local.get $new
      local.set $entries
    end
    local.get $entries
    i32.const 8
    i32.add
    local.get $n
    i32.const 16
    i32.mul
    i32.add
    local.get $key
    i32.store
    local.get $entries
    i32.const 8
    i32.add
    local.get $n
    i32.const 16
    i32.mul
    i32.add
    local.get $value
    i64.store offset=8
    local.get $entries
    local.get $n
    i32.const 1
    i32.add
    i32.store
    local.get $m)
  (func $map_del (param $m i32) (param $key i32) (result i32)
    (local $entries i32) (local $n i32) (local $idx i32) (local $i i32)
    (local $dst i32) (local $src i32)
    local.get $m
    local.get $key
    call $map_find
    local.set $idx
    local.get $idx
    i32.const -1
    i32.eq
    if
      i32.const 0
      return
    end
    local.get $m
    i32.load
    local.set $entries
    local.get $entries
    i32.load
    local.set $n
    local.get $idx
    local.set $i
    (block $done
      (loop $shift
        local.get $i
        i32.const 1
        i32.add
        local.get $n
        i32.ge_u
        br_if $done
        local.get $entries
        i32.const 8
        i32.add
        local.get $i
        i32.const 16
        i32.mul
        i32.add
        local.set $dst
        local.get $dst
        i32.const 16
        i32.add
        local.set $src
        local.get $dst
        local.get $src
        i32.load
        i32.store
        local.get $dst
        local.get $src
        i32.load offset=4
        i32.store offset=4
        local.get $dst
        local.get $src
        i32.load offset=8
        i32.store offset=8
        local.get $dst
        local.get $src
        i32.load offset=12
        i32.store offset=12
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $shift))
    local.get $entries
    local.get $n
    i32.const 1
    i32.sub
    i32.store
    i32.const 1)
  (func $map_clear (param $m i32) (result i32)
    local.get $m
    i32.load
    i32.const 0
    i32.store
    i32.const 1)
  (func $map_keys_snapshot (param $m i32) (result i32)
    (local $n i32) (local $out i32) (local $i i32)
    local.get $m
    call $map_len
    local.set $n
    i32.const 4
    local.get $n
    i32.const 4
    i32.mul
    i32.add
    call $alloc
    local.set $out
    local.get $out
    local.get $n
    i32.store
    (block $done
      (loop $each
        local.get $i
        local.get $n
        i32.ge_u
        br_if $done
        local.get $out
        i32.const 4
        i32.add
        local.get $i
        i32.const 4
        i32.mul
        i32.add
        local.get $m
        i32.load
        i32.const 8
        i32.add
        local.get $i
        i32.const 16
        i32.mul
        i32.add
        i32.load
        i32.store
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $each))
    local.get $out)
  (func $map_values (param $m i32) (result i32)
    (local $n i32) (local $out i32) (local $i i32)
    local.get $m
    call $map_len
    local.set $n
    local.get $n
    call $arr_alloc
    local.set $out
    (block $done
      (loop $each
        local.get $i
        local.get $n
        i32.ge_u
        br_if $done
        local.get $out
        i32.const 4
        i32.add
        local.get $i
        i32.const 8
        i32.mul
        i32.add
        local.get $m
        i32.load
        i32.const 8
        i32.add
        local.get $i
        i32.const 16
        i32.mul
        i32.add
        i64.load offset=8
        i64.store
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $each))
    local.get $out)
  (func $map_merge (param $a i32) (param $b i32) (result i32)
    (local $out i32) (local $src i32) (local $n i32) (local $i i32) (local $round i32)
    local.get $a
    call $map_len
    local.get $b
    call $map_len
    i32.add
    i32.const 4
    i32.add
    call $map_new
    local.set $out
    local.get $a
    local.set $src
    (block $rounds_done
      (loop $rounds
        local.get $src
        call $map_len
        local.set $n
        i32.const 0
        local.set $i
        (block $done
          (loop $each
            local.get $i
            local.get $n
            i32.ge_u
            br_if $done
            local.get $out
            local.get $src
            i32.load
            i32.const 8
            i32.add
            local.get $i
            i32.const 16
            i32.mul
            i32.add
            i32.load
            local.get $src
            i32.load
            i32.const 8
            i32.add
            local.get $i
            i32.const 16
            i32.mul
            i32.add
            i64.load offset=8
            call $map_set
            drop
            local.get $i
            i32.const 1
            i32.add
            local.set $i
            br $each))
        local.get $round
        i32.const 1
        i32.add
        local.set $round
        local.get $round
        i32.const 2
        i32.ge_u
        br_if $rounds_done
        local.get $b
        local.set $src
        br $rounds))
    local.get $out)
"#;

pub fn emit_wat(module: &Module) -> Result<String, String> {
    if let Some(import) = module.imports.first() {
        return Err(format!(
            "wasm subset: import \"{}\" is not supported yet",
            import.path
        ));
    }
    if let Some(extern_decl) = module.externs.first() {
        return Err(format!(
            "wasm subset: extern fn {} is not supported yet",
            extern_decl.name
        ));
    }
    let ctx = Ctx {
        functions: module
            .functions
            .iter()
            .map(|f| (f.name.as_str(), f))
            .collect(),
        records: module
            .records
            .iter()
            .map(|r| (r.name.as_str(), r))
            .collect(),
        enums: module
            .enums
            .iter()
            .map(|e| (e.name.as_str(), e))
            .collect(),
        consts: module
            .consts
            .iter()
            .map(|c| (c.name.as_str(), c))
            .collect(),
    };
    for record in &module.records {
        if record.is_interface || record.is_trait {
            return Err(format!(
                "wasm subset: interface/trait {} is not supported yet",
                record.name
            ));
        }
        if !record.type_params.is_empty() {
            return Err(format!(
                "wasm subset: generic record {} is not supported yet",
                record.name
            ));
        }
        if record.parent.is_some() || !record.interfaces.is_empty() {
            return Err(format!(
                "wasm subset: record {} with extends/implements is not supported yet",
                record.name
            ));
        }
        for (field, ty) in &record.fields {
            if !supported(ty, &ctx) {
                return Err(format!(
                    "wasm subset: record {} field '{field}' of type {ty} is not supported yet",
                    record.name
                ));
            }
        }
    }
    let mut literals: Vec<(i32, String)> = Vec::new();
    let mut next_addr: i32 = 1024;
    let mut out = String::from(
        "(module\n  (import \"env\" \"print_i64\" (func $print_i64 (param i64)))\n  (import \"env\" \"print_f64\" (func $print_f64 (param f64)))\n  (import \"env\" \"print_str\" (func $print_str (param i32 i32)))\n  (memory (export \"memory\") 16)\n  (global $heap (mut i32) (i32.const 65536))\n",
    );
    out.push_str(WASM_HELPERS);
    for function in &module.functions {
        if function.is_async || !function.type_params.is_empty() {
            return Err(format!(
                "wasm subset: function '{}' (async/generic) is not supported yet",
                function.name
            ));
        }
        let ret = ctx.ret_of(function, 0);
        wat_type(&ret, &ctx)?;
        let params: Vec<String> = function
            .args
            .iter()
            .map(|(name, ty)| {
                Ok(format!("(param ${name} {})", wat_type(ty, &ctx)?))
            })
            .collect::<Result<_, String>>()?;
        let mut locals_map: HashMap<String, Type> = function
            .args
            .iter()
            .map(|(name, ty)| (name.clone(), ctx.norm(ty)))
            .collect();
        let mut local_decls: Vec<(String, Type)> = Vec::new();
        collect_locals(&ctx, &function.body, &mut locals_map, &mut local_decls);
        let mut emitter = Emitter {
            ctx: &ctx,
            locals: function
                .args
                .iter()
                .map(|(name, ty)| (name.clone(), ctx.norm(ty)))
                .collect(),
            out: String::new(),
            depth: 2,
            literals: Vec::new(),
            next_addr,
            temps: Vec::new(),
            loops: Vec::new(),
            loop_seq: 0,
            ret: ret.clone(),
        };
        emitter.block(&function.body)?;
        if ret != Type::Void {
            emitter.line(match ret {
                Type::Float => "f64.const 0",
                Type::Int => "i64.const 0",
                _ => "i32.const 0",
            });
        }
        let mut decls: Vec<String> = local_decls
            .iter()
            .filter(|(name, _)| !function.args.iter().any(|(a, _)| a == name))
            .map(|(name, ty)| {
                format!(
                    "(local ${name} {})",
                    wat_type(ty, &ctx).unwrap_or("i32")
                )
            })
            .collect();
        for (i, ty) in emitter.temps.iter().enumerate() {
            decls.push(format!("(local $t{i} {ty})"));
        }
        out.push_str(&format!(
            "  (func ${} (export \"{}\") {} {} {}\n",
            function.name,
            function.name,
            params.join(" "),
            if ret == Type::Void {
                String::new()
            } else {
                format!("(result {})", wat_type(&ret, &ctx)?)
            },
            decls.join(" ")
        ));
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
