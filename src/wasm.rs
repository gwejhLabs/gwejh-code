//! WebAssembly text (WAT) backend.
//!
//! Supported subset: int (i64), float (f64), bool (i32, prints as
//! 1/0), str, and arrays of any supported element type: [int],
//! [str], [float], [bool], [Record], [Enum], nested arrays such as
//! [[int]], [int?] and [int!] (and deeper combinations such as
//! [[int?]] or [int?]?, since every element fits one slot),
//! length-prefixed in linear memory;
//! array elements sit in 8-byte slots after the length, so a str,
//! record, enum, nested-array, optional, or result element is its
//! pointer or variant index in the
//! low half of its slot; `append(xs, v)` copies the slots into a
//! fresh array, leaving the original unchanged, as natively, and
//! array literals take their element type from the context, so
//! `[1, none]`, `[ok(1), err("x")]`, and `[[], [1]]` work wherever
//! a [int?], [int!], or [[int]] is expected), records
//! with int/float/bool/str/array/record/map/enum/optional/
//! result fields (one 8-byte slot per field, passed and returned as a
//! pointer), record methods, and {str: T} maps for any supported
//! value type T: {str: int}, {str: float}, {str: bool},
//! {str: str}, {str: [int]}, {str: Record}, {str: Enum},
//! {str: int?}, {str: int!}, and nested {str: {str: int}} (a
//! float value travels in the same 8-byte slot as its bit
//! pattern, every other non-int value as its i32 pointer or
//! variant index in the low half, exactly like an array
//! element; a handle cell
//! pointing at a growable entry table, so growth is visible
//! through every alias), enums (an i32 variant index; print and
//! str give "Status.Done", int gives 0 for the first variant and
//! 1 for any other, exactly as natively), and optionals
//! `T?` for any supported T, including arrays and records (a
//! pointer to an 8-byte cell holding
//! the value, or 0 for none; print and str give "none"/"some(x)"),
//! and results `T!` / `(T, E)!`
//! for supported T and E, likewise including arrays and records (a
//! pointer to a 16-byte cell: an i32 tag,
//! 0 for ok and 1 for err, then the value in an 8-byte slot at
//! offset 8; `ok(x)`/`err(x)`, `if ok`, `try`, `is_none`,
//! `unwrap_or`, structural equality (also through nested arrays,
//! optionals, and results), and print/str as "ok(x)"/"err(x)").
//! Print/str matches the native formatting byte for byte,
//! including floats and maps wherever they sit: a float is
//! formatted in-module exactly as the native runtime does
//! (C `%.15g`, with `.0` appended to a bare integer result, so
//! 1.5, 2.0, and 0.1 + 0.2 print as `1.5`, `2.0`, and `0.3`,
//! and inf/nan as `inf`/`nan`), and a map prints in
//! insertion order as `{a: 1, b: 2}`, `{a: true}`, or
//! `{a: coffee}` (updating a key keeps its
//! place, deleting and re-adding moves it to the end, exactly
//! as natively). That holds inside arrays (`[1.5, 2.0]`,
//! `[{a: 1}]`), optionals and results (`some(1.5)`,
//! `ok({a: 1})`, and the container forms `[[1.5], []]`), and
//! record fields (`Name{price: 2.0, stock: {a: 1}}`,
//! `Name{score: {a: 1.5}}`), alongside
//! the existing container formatting: `[1, 2]`, `[[1], []]`
//! for a [int?] (an optional inside a container prints as a
//! 0/1-element array, a result as `[x]` or `[err, err]`, and
//! an enum as its index, exactly as natively), and
//! `Name{field: value}` for a record, and a map value in its
//! native slot form (`{a: [1, 2]}`, `{x: Item{name: pen}}`,
//! `{x: 1}` for an enum, `{x: [5], y: []}` for optionals,
//! `{x: {y: 1}}` nested). A record type that contains itself
//! (also through a map) keeps erroring by name there, as do
//! slices, spread, and comprehensions.
//! Functions, locals,
//! if/while/for-range/for-array/for-map, match (equality cases
//! over every structurally comparable subject, including
//! optionals, results, and arrays, plus binding cases
//! `case some(v)` / `case ok(v)` / `case err(e)` and `case
//! none`, which also work over optional/result records and
//! maps), if-let, if-ok, `??`,
//! `?.` field and method access, recursion, and print through
//! the host imports env.print_i64 and env.print_str (floats
//! are formatted in-module, so there is no env.print_f64).
//! Anything outside the subset is a clear error naming the
//! construct, never a silent miscompile. Assemble with wat2wasm or
//! any WAT tool. Division by zero and a missing map key trap, the
//! way WebAssembly itself reports them.

use crate::syntax::{
    chain_spine, coalesce_chain, match_binding, ConstDecl, EnumDecl, Expr, ExprKind, Function, Module, RecordDecl, Stmt, StmtKind, Type, CHAIN_FOLD_MIN,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// An element type an array literal/index/for can carry: every
/// supported non-void type, because each one fits an 8-byte slot
/// (an i64, an f64, or an i32 pointer/index in the low half).
/// That is what makes nested arrays ([[int]]), arrays of
/// optionals/results ([int?], [int!]), and deeper combinations
/// work with the one array layout. The parser spells an enum
/// element Record(name) until normalized, so both spellings
/// count, as in `supported`.
fn is_array_elem(ty: &Type, ctx: &Ctx) -> bool {
    *ty != Type::Void && supported(ty, ctx)
}

/// A map value type the subset carries: every supported
/// non-void type, because each fits the map's 8-byte slot (an
/// int as itself, a float as its bit pattern, and a bool, str,
/// array, record, enum, optional, result, or nested map as its
/// i32 pointer or variant index in the low half), the same
/// argument as `is_array_elem`.
fn is_map_value(ty: &Type, ctx: &Ctx) -> bool {
    *ty != Type::Void && supported(ty, ctx)
}

/// Pack a map value on the stack into its i64 slot, if needed.
fn map_slot_encode(ty: &Type) -> Option<&'static str> {
    match ty {
        Type::Int => None,
        Type::Float => Some("i64.reinterpret_f64"),
        _ => Some("i64.extend_i32_u"),
    }
}

/// Unpack an i64 map slot on the stack back to the value type.
fn map_slot_decode(ty: &Type) -> Option<&'static str> {
    match ty {
        Type::Int => None,
        Type::Float => Some("f64.reinterpret_i64"),
        _ => Some("i32.wrap_i64"),
    }
}

fn supported(ty: &Type, ctx: &Ctx) -> bool {
    match ty {
        Type::Int | Type::Float | Type::Bool | Type::Str | Type::Void => true,
        Type::Array(inner) => is_array_elem(inner, ctx),
        Type::Map(value) => is_map_value(value, ctx),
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
    // Scoped memo for one long-chain fold: bottom and level
    // types by node position, removed when the fold ends.
    infer_cache: RefCell<HashMap<usize, Type>>,
    infer_level: Cell<bool>,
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

    /// The element or value type of an array or map literal,
    /// from its items or values. Items that need a type context
    /// of their own (`none`, `ok(x)`/`err(x)`, an empty inner
    /// array or map) do not fix the type; a concrete sibling
    /// does, and an all-ok/err literal fixes a result type from
    /// its two sides, as natively (`[ok(1), err("x")]` is a
    /// [int!], and `{"a": ok(1), "b": err("x")}` a {str: int!}).
    fn literal_elem_type(
        &self,
        items: &[Expr],
        locals: &HashMap<String, Type>,
        depth: usize,
    ) -> Result<Type, String> {
        let mut elem: Option<Type> = None;
        let mut ok_ty: Option<Type> = None;
        let mut err_ty: Option<Type> = None;
        let mut first_err: Option<String> = None;
        for item in items {
            match self.infer(item, locals, depth) {
                Ok(ty) => {
                    if elem.is_none() {
                        elem = Some(ty);
                    }
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                    if let ExprKind::Call(name, args) = &item.kind {
                        if (name == "ok" || name == "err") && args.len() == 1 {
                            if let Ok(inner) = self.infer(&args[0], locals, depth) {
                                if name == "ok" {
                                    ok_ty.get_or_insert(inner);
                                } else {
                                    err_ty.get_or_insert(inner);
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(elem) = elem {
            return Ok(elem);
        }
        match (ok_ty, err_ty) {
            (Some(ok), Some(err)) => Ok(Type::Result(Box::new(ok), Box::new(err))),
            // One-sided, as in the checker: the missing side
            // takes the known side's type.
            (Some(ok), None) => Ok(Type::Result(
                Box::new(ok.clone()),
                Box::new(ok),
            )),
            (None, Some(err)) => Ok(Type::Result(
                Box::new(err.clone()),
                Box::new(err),
            )),
            (None, None) => Err(first_err.unwrap_or_else(|| {
                "wasm subset: cannot infer the type of an empty array; annotate it, as in let xs: [int] = [] or let xs: [float] = []"
                    .into()
            })),
        }
    }

    fn infer(
        &self,
        e: &Expr,
        locals: &HashMap<String, Type>,
        depth: usize,
    ) -> Result<Type, String> {
        if let Some(ty) = self.infer_cache.borrow().get(&e.pos) {
            return Ok(ty.clone());
        }
        if self.infer_level.get() {
            self.infer_level.set(false);
            return self.infer_inner(e, locals, depth);
        }
        if let Some((levels, operands)) = coalesce_chain(e) {
            if levels.len() >= CHAIN_FOLD_MIN {
                let types = self.infer_coalesce_chain(&levels, &operands, locals, depth)?;
                return Ok(types[types.len() - 1].clone());
            }
        }
        let (levels, bottom) = chain_spine(e);
        if levels.len() >= CHAIN_FOLD_MIN {
            let types = self.infer_chain(&levels, bottom, locals, depth)?;
            return Ok(types[types.len() - 1].clone());
        }
        self.infer_inner(e, locals, depth)
    }

    // Bottom-up types for a long flat chain, one per level.
    // Each level runs the ordinary one-level infer arm with
    // the left operand type memoized, so neither recursion
    // nor repeated left walks grow with the chain.
    fn infer_chain(
        &self,
        levels: &[&Expr],
        bottom: &Expr,
        locals: &HashMap<String, Type>,
        depth: usize,
    ) -> Result<Vec<Type>, String> {
        let enum_bottom = match (&levels[0].kind, &bottom.kind) {
            (ExprKind::Field(_, _), ExprKind::Var(name))
                if !locals.contains_key(name)
                    && self.enums.contains_key(name.as_str()) =>
            {
                Some(Type::Enum(name.clone()))
            }
            _ => None,
        };
        // A bottom that needs a context (an empty literal, none)
        // is left unmemoized: the first level arm retries it
        // and handles or reports the error as before.
        let bottom_ty = match enum_bottom {
            Some(ty) => Some(ty),
            None => self.infer(bottom, locals, depth).ok(),
        };
        if let Some(ty) = bottom_ty {
            self.infer_cache.borrow_mut().insert(bottom.pos, ty);
        }
        let mut types = Vec::with_capacity(levels.len());
        let mut result = Ok(());
        for level in levels {
            self.infer_level.set(true);
            match self.infer(level, locals, depth) {
                Ok(ty) => {
                    self.infer_cache
                        .borrow_mut()
                        .insert(level.pos, ty.clone());
                    types.push(ty);
                }
                Err(err) => {
                    result = Err(err);
                    break;
                }
            }
        }
        self.infer_level.set(false);
        {
            let mut cache = self.infer_cache.borrow_mut();
            cache.remove(&bottom.pos);
            for level in levels {
                cache.remove(&level.pos);
            }
        }
        result?;
        Ok(types)
    }

    // Level types for a long ?? chain, innermost last in
    // `levels` order (top-down): each operand must be
    // optional, and the result follows the fallback type,
    // mirroring the one-level arm.
    fn infer_coalesce_chain(
        &self,
        levels: &[&Expr],
        operands: &[&Expr],
        locals: &HashMap<String, Type>,
        depth: usize,
    ) -> Result<Vec<Type>, String> {
        let mut inners = Vec::with_capacity(levels.len());
        for operand in &operands[..operands.len() - 1] {
            let ty = self.infer(operand, locals, depth)?;
            let Type::Optional(inner) = &ty else {
                return Err(format!(
                    "wasm subset: '??' needs an optional on the left, got {ty}"
                ));
            };
            inners.push((ty.clone(), (**inner).clone()));
        }
        let last = operands[operands.len() - 1];
        let none_shadowed = locals.contains_key("none")
            || self.consts.contains_key("none");
        // Result type of the innermost level, then outward.
        let mut result = if is_none_expr(last, none_shadowed) {
            inners[inners.len() - 1].0.clone()
        } else {
            match self.infer(last, locals, depth) {
                Ok(ty) => ty,
                // A fallback that needs the inner type as its
                // context, as in `xs ?? [[]]`.
                Err(_) => inners[inners.len() - 1].1.clone(),
            }
        };
        let mut types = vec![Type::Void; levels.len()];
        for index in (0..levels.len()).rev() {
            let (left_ty, inner) = &inners[index];
            let right_ty = result.clone();
            result = if index == levels.len() - 1
                && is_none_expr(last, none_shadowed)
            {
                left_ty.clone()
            } else if right_ty == *inner {
                inner.clone()
            } else if right_ty == *left_ty {
                left_ty.clone()
            } else {
                return Err(format!(
                    "wasm subset: '??' fallback is {right_ty}, expected {inner} or {left_ty}"
                ));
            };
            types[index] = result.clone();
        }
        Ok(types)
    }

    fn infer_inner(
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
                if items.is_empty() {
                    return Err(
                        "wasm subset: cannot infer the type of an empty array; annotate it, as in let xs: [int] = [] or let xs: [float] = []"
                            .into(),
                    );
                }
                Type::Array(Box::new(
                    self.literal_elem_type(items, locals, depth)?,
                ))
            }
            ExprKind::Map(entries) => {
                if entries.is_empty() {
                    return Err(
                        "wasm subset: cannot infer the type of an empty map; annotate it, as in let m: {str: int} = {}"
                            .into(),
                    );
                }
                // The value type comes from the first value that
                // fixes one, so `{"a": [], "b": [1]}` is a
                // {str: [int]}, as natively.
                let values: Vec<Expr> =
                    entries.iter().map(|(_, value)| value.clone()).collect();
                Type::Map(Box::new(
                    self.literal_elem_type(&values, locals, depth)?,
                ))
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
                    let right_ty = match self.infer(right, locals, depth) {
                        Ok(ty) => ty,
                        // A fallback that needs the inner type as
                        // its context, as in `xs ?? [[]]`.
                        Err(_) => return Ok((**inner).clone()),
                    };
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
                "some" if args.len() == 1
                    && !locals.contains_key(name.as_str())
                    && !self.functions.contains_key(name.as_str()) =>
                {
                    Type::Optional(Box::new(
                        self.infer(&args[0], locals, depth)?,
                    ))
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
                                // A plain T appends into a [T?], as
                                // natively; none/ok/err and empty
                                // literals take the element type as
                                // their context and infer as errors
                                // here, which is fine.
                                let coerces = matches!(
                                    &*inner,
                                    Type::Optional(opt) if **opt == value_ty
                                );
                                if value_ty != *inner && !coerces {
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
                "map_values" => match args.first() {
                    Some(arg) => match self.infer(arg, locals, depth) {
                        Ok(Type::Map(value)) => Type::Array(value),
                        // An empty literal cannot infer; keep
                        // the old [int] reading for it.
                        Err(_) => Type::Array(Box::new(Type::Int)),
                        Ok(other) => {
                            return Err(format!(
                                "wasm subset: map_values on {other} is not supported yet"
                            ));
                        }
                    },
                    None => {
                        return Err("wasm subset: map_values needs arguments".into())
                    }
                },
                "map_merge" => {
                    // An empty literal argument cannot infer, so
                    // take the map type from whichever side can.
                    let mut found = None;
                    for arg in args {
                        if let Ok(Type::Map(value)) =
                            self.infer(arg, locals, depth)
                        {
                            found = Some(Type::Map(value));
                            break;
                        }
                    }
                    found.unwrap_or(Type::Map(Box::new(Type::Int)))
                }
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
    /// Binding-pattern names currently in scope, mapped to
    /// their unique WAT local (one per case, so the same name
    /// can bind different types in sibling cases).
    renames: HashMap<String, String>,
    out: String,
    depth: usize,
    literals: Vec<(i32, String)>,
    next_addr: i32,
    temps: Vec<&'static str>,
    loops: Vec<(String, String)>,
    loop_seq: usize,
    label_seq: usize,
    ret: Type,
    chain_stack: HashSet<usize>,
    chain_types: HashMap<usize, Type>,
    chain_level: bool,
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

    fn fresh_label(&mut self, base: &str) -> String {
        self.label_seq += 1;
        format!("{base}_{}", self.label_seq)
    }

    fn infer(&self, e: &Expr) -> Result<Type, String> {
        if let Some(ty) = self.chain_types.get(&e.pos) {
            return Ok(ty.clone());
        }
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
        // An array literal takes the expected element type as the
        // context for every item, which is what lets `[1, none]`,
        // `[ok(1), err("x")]`, and `[[], [1]]` emit against a
        // [int?], [int!], or [[int]].
        if let Type::Array(elem) = expected {
            if let ExprKind::Array(items) = &e.kind {
                let elem = (**elem).clone();
                return self.array_literal(items, Some(&elem));
            }
        }
        // A map literal takes the expected value type as the
        // context for every value, which is what lets
        // `{"a": [1, none]}` and `{"a": none}` emit against a
        // {str: [int?]} or {str: int?}.
        if let Type::Map(value) = expected {
            if let ExprKind::Map(entries) = &e.kind {
                let value = (**value).clone();
                return self.map_literal(entries, Some(&value));
            }
        }
        // A ternary against a known type: each branch takes that
        // type as its context, as in `let ys: [int?] = c ? [1] :
        // [none, 2]`, where neither branch infers [int?] alone.
        if let ExprKind::Choose(cond, yes, no) = &e.kind {
            if self.infer(e).ok().as_ref() != Some(expected) {
                let result = wat_type(expected, self.ctx)?;
                if result.is_empty() {
                    return Err("wasm subset: ternary with a void branch".into());
                }
                let expected = expected.clone();
                self.expr(cond)?;
                self.line(&format!("if (result {result})"));
                self.depth += 1;
                self.expr_expected(yes, &expected)?;
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.expr_expected(no, &expected)?;
                self.depth -= 1;
                self.line("end");
                return Ok(());
            }
        }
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
            if let ExprKind::Array(items) = &e.kind {
                if let Type::Array(elem) = &**inner {
                    let elem = (**elem).clone();
                    self.array_literal(items, Some(&elem))?;
                    return self.box_value(inner);
                }
            }
            if let ExprKind::Call(name, args) = &e.kind {
                if name == "some"
                    && args.len() == 1
                    && !self.locals.contains_key(name.as_str())
                    && !self.ctx.functions.contains_key(name.as_str())
                {
                    let inner = (**inner).clone();
                    self.expr_expected(&args[0], &inner)?;
                    return self.box_value(&inner);
                }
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
                    // An array literal whose items need a context
                    // (`[1, none]` against a [int?]?), and an
                    // empty array/map literal, box against the
                    // inner type.
                    if let ExprKind::Array(items) = &e.kind {
                        if let Type::Array(elem) = &**inner {
                            let elem = (**elem).clone();
                            self.array_literal(items, Some(&elem))?;
                            return self.box_value(inner);
                        }
                    }
                    // A map literal whose values need a context
                    // (`{"a": none}` against a {str: int?}?)
                    // boxes against the inner map type.
                    if let ExprKind::Map(entries) = &e.kind {
                        if let Type::Map(value) = &**inner {
                            let value = (**value).clone();
                            self.map_literal(entries, Some(&value))?;
                            return self.box_value(inner);
                        }
                    }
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

    /// Emit an array literal. Every supported array shares the
    /// layout: a length prefix then one 8-byte slot per element
    /// (an i64, an f64, or an i32 pointer/index in the low half
    /// of the slot), so nested arrays and optional/result
    /// elements are just pointers in their slots. `expected` is
    /// the element type from the surrounding context, when there
    /// is one; each item is emitted against it, so `none`,
    /// `ok(x)`/`err(x)`, and empty inner arrays get their type.
    fn array_literal(
        &mut self,
        items: &[Expr],
        expected: Option<&Type>,
    ) -> Result<(), String> {
        let elem_ty = match expected {
            Some(elem) => self.ctx.norm(elem),
            None => self
                .ctx
                .literal_elem_type(items, &self.locals, 0)?,
        };
        if !is_array_elem(&elem_ty, self.ctx) {
            return Err(format!(
                "wasm subset: array of {elem_ty} is not supported yet"
            ));
        }
        // A concrete item of another type is a mix, named as
        // before; items that need the element type as context
        // (none, ok/err, an empty array) and a plain T among
        // T? items are not.
        for item in items {
            // A nested literal, a ternary, and none/ok/err take
            // the element type as their context; expr_expected
            // below validates their insides against it.
            if matches!(
                &item.kind,
                ExprKind::Array(_)
                    | ExprKind::Map(_)
                    | ExprKind::Choose(..)
                    | ExprKind::NoneLit
            ) || matches!(
                &item.kind,
                ExprKind::Call(name, _) if name == "ok" || name == "err"
            ) {
                continue;
            }
            if let Ok(ty) = self.infer(item) {
                let coerces = matches!(
                    &elem_ty,
                    Type::Optional(inner) if **inner == ty
                );
                if ty != elem_ty && !coerces {
                    return Err(format!(
                        "wasm subset: array mixes {elem_ty} and {ty} elements"
                    ));
                }
            }
        }
        let store = store_instr(&elem_ty);
        let tmp = self.fresh("i32");
        self.line(&format!("i32.const {}", items.len()));
        self.line("call $arr_alloc");
        self.line(&format!("local.set ${tmp}"));
        for (i, item) in items.iter().enumerate() {
            self.line(&format!("local.get ${tmp}"));
            self.line(&format!("i32.const {}", 4 + i * 8));
            self.line("i32.add");
            self.expr_expected(item, &elem_ty)?;
            self.line(store);
        }
        self.line(&format!("local.get ${tmp}"));
        Ok(())
    }

    /// Emit a map literal. Every supported value shares the
    /// 8-byte slot (see `is_map_value`), so an array, record,
    /// enum, optional, result, or nested-map value is just its
    /// i32 in the low half. `expected` is the value type from
    /// the surrounding context, when there is one; each value
    /// is emitted against it, so `none`, `ok(x)`/`err(x)`, and
    /// empty inner arrays or maps get their type. An empty
    /// literal with no context keeps the plain empty map: the
    /// layout is the same whatever the value type.
    fn map_literal(
        &mut self,
        entries: &[(Expr, Expr)],
        expected: Option<&Type>,
    ) -> Result<(), String> {
        for (key, _) in entries {
            if self.infer(key)? != Type::Str {
                return Err(
                    "wasm subset: map keys must be str in the wasm subset".into(),
                );
            }
        }
        let value_ty = match expected {
            Some(value) => Some(self.ctx.norm(value)),
            None if entries.is_empty() => None,
            None => {
                let values: Vec<Expr> =
                    entries.iter().map(|(_, value)| value.clone()).collect();
                Some(
                    self.ctx
                        .literal_elem_type(&values, &self.locals, 0)?,
                )
            }
        };
        if let Some(value_ty) = &value_ty {
            if !is_map_value(value_ty, self.ctx) {
                return Err(format!(
                    "wasm subset: map of {value_ty} is not supported yet"
                ));
            }
            // A concrete value of another type is a mix, named
            // as before; values that need the value type as
            // context (none, ok/err, a nested literal) and a
            // plain T among T? values are not.
            for (_, value) in entries {
                if matches!(
                    &value.kind,
                    ExprKind::Array(_)
                        | ExprKind::Map(_)
                        | ExprKind::Choose(..)
                        | ExprKind::NoneLit
                ) || matches!(
                    &value.kind,
                    ExprKind::Call(name, _) if name == "ok" || name == "err"
                ) {
                    continue;
                }
                if let Ok(ty) = self.infer(value) {
                    let coerces = matches!(
                        value_ty,
                        Type::Optional(inner) if **inner == ty
                    );
                    if ty != *value_ty && !coerces {
                        return Err(format!(
                            "wasm subset: map mixes {value_ty} and {ty} values"
                        ));
                    }
                }
            }
        }
        let tmp = self.fresh("i32");
        self.line(&format!("i32.const {}", entries.len().max(4)));
        self.line("call $map_new");
        self.line(&format!("local.set ${tmp}"));
        for (key, value) in entries {
            self.line(&format!("local.get ${tmp}"));
            self.expr(key)?;
            match &value_ty {
                Some(value_ty) => {
                    self.expr_expected(value, value_ty)?;
                    if let Some(instr) = map_slot_encode(value_ty) {
                        self.line(instr);
                    }
                }
                None => self.expr(value)?,
            }
            self.line("call $map_set");
            self.line("drop");
        }
        self.line(&format!("local.get ${tmp}"));
        Ok(())
    }

    /// Whether print/str can format this type exactly as
    /// natively. Only a record type that contains itself
    /// (directly, or through an array, optional, result, or
    /// map) cannot; floats and maps format exactly, and
    /// everything else recurses through arrays, maps,
    /// optionals, results, and record fields.
    fn str_formattable(&self, ty: &Type, visiting: &mut Vec<String>) -> bool {
        // Record fields keep the parser's Record(name) spelling
        // of an enum type; normalize before matching.
        let ty = &self.ctx.norm(ty);
        match ty {
            Type::Int | Type::Float | Type::Bool | Type::Str | Type::Enum(_) => {
                true
            }
            Type::Map(value) => self.str_formattable(value, visiting),
            Type::Optional(inner) => self.str_formattable(inner, visiting),
            Type::Result(ok, err) => {
                self.str_formattable(ok, visiting)
                    && self.str_formattable(err, visiting)
            }
            Type::Array(elem) => self.str_formattable(elem, visiting),
            Type::Record(name) => {
                if visiting.iter().any(|seen| seen == name) {
                    return false;
                }
                let Some(decl) = self.ctx.records.get(name.as_str()) else {
                    return false;
                };
                visiting.push(name.clone());
                let ok = decl
                    .fields
                    .iter()
                    .all(|(_, field_ty)| self.str_formattable(field_ty, visiting));
                visiting.pop();
                ok
            }
            _ => false,
        }
    }

    /// Convert the value already on the stack to a str pointer,
    /// matching native print/str formatting: "Status.Done",
    /// "true"/"false", "none"/"some(x)", "ok(x)"/"err(x)", and
    /// the native container formatting "[1, 2]" /
    /// "Name{field: value}". Inside a container the native
    /// formatting is representation-based, and this matches it
    /// byte for byte: an enum is its index, an optional is a
    /// 0/1-element array ("[1]" or "[]"), and a result is "[x]"
    /// for ok or "[err, err]" for err.
    fn str_of_value(&mut self, ty: &Type) -> Result<(), String> {
        if !self.str_formattable(ty, &mut Vec::new()) {
            return Err(format!(
                "wasm subset: str({ty}) formatting is not supported yet"
            ));
        }
        self.str_of_value_mode(ty, false, &mut Vec::new())
    }

    fn str_of_value_mode(
        &mut self,
        ty: &Type,
        nested: bool,
        visiting: &mut Vec<String>,
    ) -> Result<(), String> {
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
            Type::Enum(name) if nested => {
                let _ = name;
                self.line("i64.extend_i32_u");
                self.line("call $i64_to_str");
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
            Type::Optional(inner) => {
                let inner = (**inner).clone();
                let (missing, prefix, suffix) = if nested {
                    ("[]", "[", "]")
                } else {
                    ("none", "some(", ")")
                };
                let tmp = self.fresh("i32");
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.eqz");
                self.line("if (result i32)");
                self.depth += 1;
                self.str_literal(missing);
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.str_literal(prefix);
                self.line(&format!("local.get ${tmp}"));
                self.line(load_instr(&inner));
                self.str_of_value_mode(&inner, nested, visiting)?;
                self.line("call $str_concat");
                self.str_literal(suffix);
                self.line("call $str_concat");
                self.depth -= 1;
                self.line("end");
                Ok(())
            }
            Type::Result(ok, err) => {
                let (ok, err) = ((**ok).clone(), (**err).clone());
                let tmp = self.fresh("i32");
                self.line(&format!("local.set ${tmp}"));
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.load");
                self.line("if (result i32)");
                self.depth += 1;
                if nested {
                    self.str_literal("[");
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.const 8");
                    self.line("i32.add");
                    self.line(load_instr(&err));
                    self.str_of_value_mode(&err, true, visiting)?;
                    self.line("call $str_concat");
                    self.str_literal(", ");
                    self.line("call $str_concat");
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.const 8");
                    self.line("i32.add");
                    self.line(load_instr(&err));
                    self.str_of_value_mode(&err, true, visiting)?;
                    self.line("call $str_concat");
                    self.str_literal("]");
                    self.line("call $str_concat");
                } else {
                    self.str_literal("err(");
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.const 8");
                    self.line("i32.add");
                    self.line(load_instr(&err));
                    self.str_of_value_mode(&err, false, visiting)?;
                    self.line("call $str_concat");
                    self.str_literal(")");
                    self.line("call $str_concat");
                }
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                self.str_literal(if nested { "[" } else { "ok(" });
                self.line(&format!("local.get ${tmp}"));
                self.line("i32.const 8");
                self.line("i32.add");
                self.line(load_instr(&ok));
                self.str_of_value_mode(&ok, nested, visiting)?;
                self.line("call $str_concat");
                self.str_literal(if nested { "]" } else { ")" });
                self.line("call $str_concat");
                self.depth -= 1;
                self.line("end");
                Ok(())
            }
            Type::Float => {
                // $f64_to_str reproduces the native %.15g
                // formatting exactly (see the helper), nested
                // or not: the native slot formatting for a
                // float is the same inside a container.
                self.line("call $f64_to_str");
                Ok(())
            }
            Type::Map(value) => {
                if !is_map_value(value, self.ctx) {
                    return Err(format!(
                        "wasm subset: str({{str:{value}}}) formatting is not supported yet"
                    ));
                }
                let value = self.ctx.norm(value);
                // Entries sit in insertion order in the entry
                // table (update in place, delete shifts, as
                // natively), so a plain walk prints the native
                // order: {a: 1, b: 2}, {} when empty, keys raw.
                let map = self.fresh("i32");
                self.line(&format!("local.set ${map}"));
                let entries = self.fresh("i32");
                self.line(&format!("local.get ${map}"));
                self.line("i32.load");
                self.line(&format!("local.set ${entries}"));
                let out = self.fresh("i32");
                self.str_literal("{");
                self.line(&format!("local.set ${out}"));
                let idx = self.fresh("i32");
                self.line("i32.const 0");
                self.line(&format!("local.set ${idx}"));
                let done = self.fresh_label("map_str_done");
                let each = self.fresh_label("map_str_each");
                self.line(&format!("block ${done}"));
                self.depth += 1;
                self.line(&format!("loop ${each}"));
                self.depth += 1;
                self.line(&format!("local.get ${idx}"));
                self.line(&format!("local.get ${entries}"));
                self.line("i32.load");
                self.line("i32.ge_u");
                self.line(&format!("br_if ${done}"));
                self.line(&format!("local.get ${idx}"));
                self.line("if");
                self.depth += 1;
                self.line(&format!("local.get ${out}"));
                self.str_literal(", ");
                self.line("call $str_concat");
                self.line(&format!("local.set ${out}"));
                self.depth -= 1;
                self.line("end");
                // out += key
                self.line(&format!("local.get ${out}"));
                self.line(&format!("local.get ${entries}"));
                self.line("i32.const 8");
                self.line("i32.add");
                self.line(&format!("local.get ${idx}"));
                self.line("i32.const 16");
                self.line("i32.mul");
                self.line("i32.add");
                self.line("i32.load");
                self.line("call $str_concat");
                self.line(&format!("local.set ${out}"));
                // out += ": "
                self.line(&format!("local.get ${out}"));
                self.str_literal(": ");
                self.line("call $str_concat");
                self.line(&format!("local.set ${out}"));
                // out += str(value)
                self.line(&format!("local.get ${out}"));
                self.line(&format!("local.get ${entries}"));
                self.line("i32.const 8");
                self.line("i32.add");
                self.line(&format!("local.get ${idx}"));
                self.line("i32.const 16");
                self.line("i32.mul");
                self.line("i32.add");
                self.line("i64.load offset=8");
                if let Some(instr) = map_slot_decode(&value) {
                    self.line(instr);
                }
                // Nested formatting is the native slot form:
                // true/false for a bool, the raw text for a str,
                // [1, 2] for an array, the index for an enum,
                // [x]/[] for an optional, and so on.
                self.str_of_value_mode(&value, true, visiting)?;
                self.line("call $str_concat");
                self.line(&format!("local.set ${out}"));
                self.line(&format!("local.get ${idx}"));
                self.line("i32.const 1");
                self.line("i32.add");
                self.line(&format!("local.set ${idx}"));
                self.line(&format!("br ${each}"));
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
                self.line(&format!("local.get ${out}"));
                self.str_literal("}");
                self.line("call $str_concat");
                Ok(())
            }
            Type::Array(elem) => {
                let elem = (**elem).clone();
                let arr = self.fresh("i32");
                self.line(&format!("local.set ${arr}"));
                let out = self.fresh("i32");
                self.str_literal("[");
                self.line(&format!("local.set ${out}"));
                let idx = self.fresh("i32");
                self.line("i32.const 0");
                self.line(&format!("local.set ${idx}"));
                let done = self.fresh_label("str_done");
                let each = self.fresh_label("str_each");
                self.line(&format!("block ${done}"));
                self.depth += 1;
                self.line(&format!("loop ${each}"));
                self.depth += 1;
                self.line(&format!("local.get ${idx}"));
                self.line(&format!("local.get ${arr}"));
                self.line("call $str_len");
                self.line("i32.ge_u");
                self.line(&format!("br_if ${done}"));
                self.line(&format!("local.get ${idx}"));
                self.line("if");
                self.depth += 1;
                self.line(&format!("local.get ${out}"));
                self.str_literal(", ");
                self.line("call $str_concat");
                self.line(&format!("local.set ${out}"));
                self.depth -= 1;
                self.line("end");
                self.line(&format!("local.get ${out}"));
                self.line(&format!("local.get ${arr}"));
                self.line(&format!("local.get ${idx}"));
                self.line("i32.const 8");
                self.line("i32.mul");
                self.line("i32.add");
                self.line("i32.const 4");
                self.line("i32.add");
                self.line(load_instr(&elem));
                self.str_of_value_mode(&elem, true, visiting)?;
                self.line("call $str_concat");
                self.line(&format!("local.set ${out}"));
                self.line(&format!("local.get ${idx}"));
                self.line("i32.const 1");
                self.line("i32.add");
                self.line(&format!("local.set ${idx}"));
                self.line(&format!("br ${each}"));
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
                self.line(&format!("local.get ${out}"));
                self.str_literal("]");
                self.line("call $str_concat");
                Ok(())
            }
            Type::Record(name) => {
                let decl = *self.ctx.records.get(name.as_str()).ok_or_else(|| {
                    format!("wasm subset: unknown record '{name}'")
                })?;
                let fields: Vec<(String, Type)> = decl
                    .fields
                    .iter()
                    .map(|(field, field_ty)| {
                        (field.clone(), self.ctx.norm(field_ty))
                    })
                    .collect();
                let tmp = self.fresh("i32");
                self.line(&format!("local.set ${tmp}"));
                let out = self.fresh("i32");
                self.str_literal(&format!("{name}{{"));
                self.line(&format!("local.set ${out}"));
                visiting.push(name.clone());
                for (i, (field, field_ty)) in fields.iter().enumerate() {
                    self.line(&format!("local.get ${out}"));
                    self.str_literal(&format!(
                        "{}{field}: ",
                        if i == 0 { "" } else { ", " }
                    ));
                    self.line("call $str_concat");
                    self.line(&format!("local.get ${tmp}"));
                    self.line(&format!("i32.const {}", i * 8));
                    self.line("i32.add");
                    self.line(load_instr(field_ty));
                    let result =
                        self.str_of_value_mode(field_ty, true, visiting);
                    if let Err(err) = result {
                        visiting.pop();
                        return Err(err);
                    }
                    self.line("call $str_concat");
                    self.line(&format!("local.set ${out}"));
                }
                visiting.pop();
                self.line(&format!("local.get ${out}"));
                self.str_literal("}");
                self.line("call $str_concat");
                Ok(())
            }
            other => Err(format!(
                "wasm subset: str({other}) formatting is not supported yet"
            )),
        }
    }

    /// Whether `==` can compare this type structurally, exactly
    /// as natively: scalars, and arrays, optionals, and results
    /// of comparable types, however deeply nested. Records and
    /// maps keep erroring by name.
    fn eq_supported(&self, ty: &Type) -> bool {
        match ty {
            Type::Int | Type::Float | Type::Bool | Type::Str | Type::Enum(_) => {
                true
            }
            Type::Array(elem) => self.eq_supported(elem),
            Type::Optional(inner) => self.eq_supported(inner),
            Type::Result(ok, err) => {
                self.eq_supported(ok) && self.eq_supported(err)
            }
            _ => false,
        }
    }

    /// Compare the two values of type `ty` already on the stack
    /// (left, then right) and leave an i32 0/1.
    fn eq_value(&mut self, ty: &Type) -> Result<(), String> {
        match ty {
            Type::Str => {
                self.line("call $str_eq");
                Ok(())
            }
            Type::Int => {
                self.line("i64.eq");
                Ok(())
            }
            Type::Float => {
                self.line("f64.eq");
                Ok(())
            }
            Type::Bool | Type::Enum(_) => {
                self.line("i32.eq");
                Ok(())
            }
            Type::Array(elem) => {
                let elem = (**elem).clone();
                let b = self.fresh("i32");
                self.line(&format!("local.set ${b}"));
                let a = self.fresh("i32");
                self.line(&format!("local.set ${a}"));
                let res = self.fresh("i32");
                self.line("i32.const 1");
                self.line(&format!("local.set ${res}"));
                let idx = self.fresh("i32");
                self.line("i32.const 0");
                self.line(&format!("local.set ${idx}"));
                self.line(&format!("local.get ${a}"));
                self.line("call $str_len");
                self.line(&format!("local.get ${b}"));
                self.line("call $str_len");
                self.line("i32.ne");
                self.line("if");
                self.depth += 1;
                self.line("i32.const 0");
                self.line(&format!("local.set ${res}"));
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                let done = self.fresh_label("eq_done");
                let each = self.fresh_label("eq_each");
                self.line(&format!("block ${done}"));
                self.depth += 1;
                self.line(&format!("loop ${each}"));
                self.depth += 1;
                self.line(&format!("local.get ${idx}"));
                self.line(&format!("local.get ${a}"));
                self.line("call $str_len");
                self.line("i32.ge_u");
                self.line(&format!("br_if ${done}"));
                for arr in [&a, &b] {
                    self.line(&format!("local.get ${arr}"));
                    self.line(&format!("local.get ${idx}"));
                    self.line("i32.const 8");
                    self.line("i32.mul");
                    self.line("i32.add");
                    self.line("i32.const 4");
                    self.line("i32.add");
                    self.line(load_instr(&elem));
                }
                self.eq_value(&elem)?;
                self.line("i32.eqz");
                self.line("if");
                self.depth += 1;
                self.line("i32.const 0");
                self.line(&format!("local.set ${res}"));
                self.line(&format!("br ${done}"));
                self.depth -= 1;
                self.line("end");
                self.line(&format!("local.get ${idx}"));
                self.line("i32.const 1");
                self.line("i32.add");
                self.line(&format!("local.set ${idx}"));
                self.line(&format!("br ${each}"));
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
                self.line(&format!("local.get ${res}"));
                Ok(())
            }
            Type::Optional(inner) => {
                let inner = (**inner).clone();
                let b = self.fresh("i32");
                self.line(&format!("local.set ${b}"));
                let a = self.fresh("i32");
                self.line(&format!("local.set ${a}"));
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
                self.eq_value(&inner)?;
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
                Ok(())
            }
            Type::Result(ok, err) => {
                let (ok, err) = ((**ok).clone(), (**err).clone());
                let b = self.fresh("i32");
                self.line(&format!("local.set ${b}"));
                let a = self.fresh("i32");
                self.line(&format!("local.set ${a}"));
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
                // Same tag: compare the value slot with the ok
                // or err type as appropriate.
                self.line(&format!("local.get ${a}"));
                self.line("i32.load");
                self.line("if (result i32)");
                self.depth += 1;
                for tmp in [&a, &b] {
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.const 8");
                    self.line("i32.add");
                    self.line(load_instr(&err));
                }
                self.eq_value(&err)?;
                self.depth -= 1;
                self.line("else");
                self.depth += 1;
                for tmp in [&a, &b] {
                    self.line(&format!("local.get ${tmp}"));
                    self.line("i32.const 8");
                    self.line("i32.add");
                    self.line(load_instr(&ok));
                }
                self.eq_value(&ok)?;
                self.depth -= 1;
                self.line("end");
                self.depth -= 1;
                self.line("end");
                Ok(())
            }
            other => Err(format!(
                "wasm subset: structural equality on {other} is not supported yet"
            )),
        }
    }

    fn expr(&mut self, e: &Expr) -> Result<(), String> {
        // A node already emitted by a chain fold: its value is
        // on the stack, so the level arm that asks for it again
        // is a no-op.
        if self.chain_stack.contains(&e.pos) {
            return Ok(());
        }
        if self.chain_level {
            self.chain_level = false;
            return self.expr_inner(e);
        }
        if let Some((levels, operands)) = coalesce_chain(e) {
            if levels.len() >= CHAIN_FOLD_MIN {
                return self.expr_coalesce_chain(&levels, &operands);
            }
        }
        let (levels, bottom) = chain_spine(e);
        if levels.len() < CHAIN_FOLD_MIN {
            return self.expr_inner(e);
        }
        // Long flat chain: emit the bottom operand, then each
        // level with the ordinary one-level arm. The left value
        // stays on the stack between levels, exactly as the
        // recursive walk leaves it, so the WAT is unchanged in
        // shape and neither walk recurses per link.
        let types = self
            .ctx
            .infer_chain(&levels, bottom, &self.locals.clone(), 0)?;
        for (level, ty) in levels.iter().zip(&types) {
            self.chain_types.insert(level.pos, ty.clone());
        }
        let enum_bottom = matches!(
            (&levels[0].kind, &bottom.kind),
            (ExprKind::Field(_, _), ExprKind::Var(name))
                if !self.locals.contains_key(name)
                    && self.ctx.enums.contains_key(name.as_str())
        );
        let mut result = if enum_bottom {
            Ok(())
        } else {
            self.expr(bottom)
        };
        if result.is_ok() {
            self.chain_stack.insert(bottom.pos);
            for level in &levels {
                self.chain_level = true;
                result = self.expr(level);
                self.chain_level = false;
                if result.is_err() {
                    break;
                }
                self.chain_stack.insert(level.pos);
            }
        }
        self.chain_stack.remove(&bottom.pos);
        for level in &levels {
            self.chain_stack.remove(&level.pos);
            self.chain_types.remove(&level.pos);
        }
        result
    }

    // A long ?? chain emitted flat: one result local, one done
    // flag, and a sequential block per operand, so neither
    // this walk nor the WAT nesting grows with the chain.
    fn expr_coalesce_chain(
        &mut self,
        levels: &[&Expr],
        operands: &[&Expr],
    ) -> Result<(), String> {
        let locals = self.locals.clone();
        let types = self
            .ctx
            .infer_coalesce_chain(levels, operands, &locals, 0)?;
        let result_ty = types[0].clone();
        let result = self.fresh(wat_type(&result_ty, self.ctx)?);
        let done = self.fresh("i32");
        self.line("i32.const 0");
        self.line(&format!("local.set ${done}"));
        for (index, operand) in
            operands[..operands.len() - 1].iter().enumerate()
        {
            let guarded = index > 0;
            if guarded {
                self.line(&format!("local.get ${done}"));
                self.line("i32.eqz");
                self.line("if");
                self.depth += 1;
            }
            let tmp = self.fresh("i32");
            self.expr(operand)?;
            self.line(&format!("local.set ${tmp}"));
            self.line(&format!("local.get ${tmp}"));
            self.line("if");
            self.depth += 1;
            if matches!(result_ty, Type::Optional(_)) {
                self.line(&format!("local.get ${tmp}"));
            } else {
                let inner = match self.infer(operand)? {
                    Type::Optional(inner) => *inner,
                    _ => unreachable!("checked coalesce operand"),
                };
                self.line(&format!("local.get ${tmp}"));
                self.line(load_instr(&inner));
            }
            self.line(&format!("local.set ${result}"));
            self.line("i32.const 1");
            self.line(&format!("local.set ${done}"));
            self.depth -= 1;
            self.line("end");
            if guarded {
                self.depth -= 1;
                self.line("end");
            }
        }
        self.line(&format!("local.get ${done}"));
        self.line("i32.eqz");
        self.line("if");
        self.depth += 1;
        self.expr_expected(operands[operands.len() - 1], &result_ty)?;
        self.line(&format!("local.set ${result}"));
        self.depth -= 1;
        self.line("end");
        self.line(&format!("local.get ${result}"));
        Ok(())
    }

    fn expr_inner(&mut self, e: &Expr) -> Result<(), String> {
        match &e.kind {
            ExprKind::Int(n) => self.line(&format!("i64.const {n}")),
            ExprKind::Float(x) => self.line(&format!("f64.const {x:?}")),
            ExprKind::Bool(b) => self.line(&format!("i32.const {}", i32::from(*b))),
            ExprKind::Var(name) => {
                if self.locals.contains_key(name) {
                    let wat = self.renames.get(name).unwrap_or(name);
                    self.line(&format!("local.get ${wat}"));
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
                    if !matches!(
                        &right_ty,
                        Type::Map(value) if is_map_value(value, self.ctx)
                    ) {
                        return Err(format!(
                            "wasm subset: 'in' on {right_ty} is not supported yet (only key in a map)"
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
                    if !self.eq_supported(&left_ty) {
                        return Err(format!(
                            "wasm subset: structural equality on {left_ty} is not supported yet"
                        ));
                    }
                    self.expr(left)?;
                    self.expr(right)?;
                    self.eq_value(&left_ty)?;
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
                if items.is_empty() {
                    // An empty literal reaches here only with an
                    // expected type (annotated let, parameter,
                    // return, record field), which expr_expected
                    // has already checked; the layout is the
                    // same whatever the element type.
                    let tmp = self.fresh("i32");
                    self.line("i32.const 0");
                    self.line("call $arr_alloc");
                    self.line(&format!("local.set ${tmp}"));
                    self.line(&format!("local.get ${tmp}"));
                } else {
                    self.array_literal(items, None)?;
                }
            }
            ExprKind::Map(entries) => {
                self.map_literal(entries, None)?;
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
                    Type::Map(value) if is_map_value(value, self.ctx) => {
                        let value = (**value).clone();
                        if self.infer(index)? != Type::Str {
                            return Err(
                                "wasm subset: map index must be str in the wasm subset"
                                    .into(),
                            );
                        }
                        self.expr(base)?;
                        self.expr(index)?;
                        self.line("call $map_get");
                        if let Some(instr) = map_slot_decode(&value) {
                            self.line(instr);
                        }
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
            "some"
                if args.len() == 1
                    && !self.locals.contains_key(name)
                    && !self.ctx.functions.contains_key(name) =>
            {
                let inner = self.infer(&args[0])?;
                self.expr(&args[0])?;
                self.box_value(&inner)?;
            }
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
                        Type::Int => {
                            self.expr(arg)?;
                            self.line("call $print_i64");
                        }
                        Type::Bool => {
                            self.expr(arg)?;
                            self.line("i64.extend_i32_u");
                            self.line("call $print_i64");
                        }
                        ty @ (Type::Float
                            | Type::Map(_)
                            | Type::Enum(_)
                            | Type::Optional(_)
                            | Type::Result(..)
                            | Type::Array(_)
                            | Type::Record(_)) => {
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
                        "wasm subset: append into {ty} is not supported yet"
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
                // The fallback and the result share the map's
                // value type and cross the i64 slot packed on
                // both sides (see is_map_value).
                let value_ty = match self.infer(&args[0]) {
                    Ok(Type::Map(value)) => *value,
                    _ => self.infer(&args[2]).unwrap_or(Type::Int),
                };
                if !is_map_value(&value_ty, self.ctx) {
                    return Err(format!(
                        "wasm subset: map_get of {value_ty} is not supported yet"
                    ));
                }
                self.expr(&args[0])?;
                self.expr(&args[1])?;
                self.expr_expected(&args[2], &value_ty)?;
                if let Some(instr) = map_slot_encode(&value_ty) {
                    self.line(instr);
                }
                self.line("call $map_get_or");
                if let Some(instr) = map_slot_decode(&value_ty) {
                    self.line(instr);
                }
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
                if name == "_" {
                    self.line("drop");
                } else {
                    self.locals.insert(name.clone(), ty);
                    self.line(&format!("local.set ${name}"));
                }
            }
            StmtKind::Assign(target, op, value) => match &target.kind {
                ExprKind::Var(name) => {
                    let ty = self.locals.get(name).cloned().ok_or_else(|| {
                        format!("wasm subset: unknown variable '{name}'")
                    })?;
                    let wat = self.renames.get(name).cloned().unwrap_or_else(|| name.clone());
                    if let Some(op) = op {
                        self.line(&format!("local.get ${wat}"));
                        self.compound(&ty, op, value)?;
                    } else {
                        self.expr_expected(value, &ty)?;
                    }
                    self.line(&format!("local.set ${wat}"));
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
                    let Type::Map(value_ty) = &base_ty else {
                        return Err(format!(
                            "wasm subset: assignment into {base_ty} is not supported yet (only map entries)"
                        ));
                    };
                    if !is_map_value(value_ty, self.ctx) {
                        return Err(format!(
                            "wasm subset: assignment into {base_ty} is not supported yet"
                        ));
                    }
                    let value_ty = (**value_ty).clone();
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
                        if let Some(instr) = map_slot_decode(&value_ty) {
                            self.line(instr);
                        }
                        self.compound(&value_ty, op, value)?;
                    } else {
                        self.expr_expected(value, &value_ty)?;
                    }
                    if let Some(instr) = map_slot_encode(&value_ty) {
                        self.line(instr);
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
                self.for_loop(name, None, source, body, stmt.pos)?;
            }
            StmtKind::ForPair(first, second, source, body) => {
                self.for_loop(first, Some(second), source, body, stmt.pos)?;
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
                let ty = self.ctx.norm(&self.infer(subject)?);
                if ty == Type::Void || !supported(&ty, self.ctx) {
                    return Err(format!(
                        "wasm subset: match on {ty} is not supported yet"
                    ));
                }
                // The subject is evaluated once, then compared
                // against each case in order. Equality cases
                // need a structurally comparable subject (as
                // `==` does); binding and `none` cases only
                // test the optional/result cell, so they also
                // work over records and maps.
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
                if name == "_" {
                    self.line("drop");
                } else {
                    self.locals.insert(name.clone(), inner);
                    self.line(&format!("local.set ${name}"));
                }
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
        // A binding case tests the optional/result cell and
        // binds its payload; no equality is involved.
        let binding = match_binding(pattern);
        if let Some((kind, name, _)) = binding {
            let inner = match (kind, ty) {
                ("some", Type::Optional(inner)) => (**inner).clone(),
                ("ok", Type::Result(ok, _)) => (**ok).clone(),
                ("err", Type::Result(_, err)) => (**err).clone(),
                _ => {
                    return Err(format!(
                        "wasm subset: match case {kind}(...) needs {}, subject is {ty}",
                        if kind == "some" {
                            "an optional T?"
                        } else {
                            "a result T!"
                        }
                    ));
                }
            };
            wat_type(&inner, self.ctx)?;
            self.line(&format!("local.get ${tmp}"));
            if kind != "some" {
                self.line("i32.load");
                if kind == "ok" {
                    self.line("i32.eqz");
                }
            }
            self.line("if");
            self.depth += 1;
            self.line(&format!("local.get ${tmp}"));
            if kind != "some" {
                self.line("i32.const 8");
                self.line("i32.add");
            }
            self.line(load_instr(&inner));
            let saved_ty = self.locals.get(name).cloned();
            let saved_wat = self.renames.get(name).cloned();
            if name == "_" {
                self.line("drop");
            } else {
                let wat = format!("{name}-match-{}", pattern.pos);
                self.locals.insert(name.to_string(), inner);
                self.renames.insert(name.to_string(), wat.clone());
                self.line(&format!("local.set ${wat}"));
            }
            let result = self.block(body);
            match saved_ty {
                Some(saved) => {
                    self.locals.insert(name.to_string(), saved);
                }
                None => {
                    self.locals.remove(name);
                }
            }
            match saved_wat {
                Some(saved) => {
                    self.renames.insert(name.to_string(), saved);
                }
                None => {
                    self.renames.remove(name);
                }
            }
            result?;
            self.depth -= 1;
        } else if matches!(ty, Type::Optional(_))
            && is_none_expr(
                pattern,
                self.locals.contains_key("none")
                    || self.ctx.consts.contains_key("none"),
            )
        {
            self.line(&format!("local.get ${tmp}"));
            self.line("i32.eqz");
            self.line("if");
            self.depth += 1;
            self.block(body)?;
            self.depth -= 1;
        } else {
            if !self.eq_supported(ty) {
                return Err(format!(
                    "wasm subset: match on {ty} is not supported yet"
                ));
            }
            self.line(&format!("local.get ${tmp}"));
            self.expr_expected(pattern, ty)?;
            self.eq_value(ty)?;
            self.line("if");
            self.depth += 1;
            self.block(body)?;
            self.depth -= 1;
        }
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
        pos: usize,
    ) -> Result<(), String> {
        // `_` binds nothing; give each discard loop its own local
        // (by source position) so nested discards cannot clash.
        let name_owned;
        let name = if name == "_" {
            name_owned = format!("discard-{pos}");
            &name_owned
        } else {
            name
        };
        let second_owned = second.map(|s| {
            if s == "_" {
                format!("discard2-{pos}")
            } else {
                s.clone()
            }
        });
        let second = second_owned.as_ref();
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
        let is_map = matches!(
            &source_ty,
            Type::Map(value) if is_map_value(value, self.ctx)
        );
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
                "wasm subset: for over {source_ty} is not supported yet (only range, an array, and a map)"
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
        let pos = stmt.pos;
        match &stmt.kind {
            StmtKind::Let(name, annotation, value) => {
                if name != "_" {
                    let ty = match annotation {
                        Some(ty) => ctx.norm(ty),
                        None => ctx.infer(value, locals, 0).unwrap_or(Type::Int),
                    };
                    declare(name, ty, locals, out);
                }
            }
            StmtKind::If(_, yes, no) => {
                collect_locals(ctx, yes, locals, out);
                collect_locals(ctx, no, locals, out);
            }
            StmtKind::While(_, body) | StmtKind::Provide(_, body) => {
                collect_locals(ctx, body, locals, out)
            }
            StmtKind::Match(subject, cases, otherwise) => {
                let subject_ty = ctx
                    .infer(subject, locals, 0)
                    .map(|ty| ctx.norm(&ty))
                    .ok();
                for (pattern, body) in cases {
                    let bound = match_binding(pattern).and_then(|(kind, name, _)| {
                        let inner = match (kind, &subject_ty) {
                            ("some", Some(Type::Optional(inner))) => (**inner).clone(),
                            ("ok", Some(Type::Result(ok, _))) => (**ok).clone(),
                            ("err", Some(Type::Result(_, err))) => (**err).clone(),
                            _ => return None,
                        };
                        Some((name, inner))
                    });
                    let saved = bound.as_ref().map(|(name, inner)| {
                        if *name != "_" {
                            // One WAT local per case, matching the
                            // emitter's rename, so sibling cases
                            // may bind one name at different types.
                            declare(
                                &format!("{name}-match-{}", pattern.pos),
                                inner.clone(),
                                locals,
                                out,
                            );
                        }
                        (name.to_string(), locals.get(*name).cloned())
                    });
                    if let Some((name, inner)) = &bound {
                        if *name != "_" {
                            locals.insert(name.to_string(), inner.clone());
                        }
                    }
                    collect_locals(ctx, body, locals, out);
                    if let Some((name, previous)) = saved {
                        match previous {
                            Some(previous) => {
                                locals.insert(name, previous);
                            }
                            None => {
                                locals.remove(&name);
                            }
                        }
                    }
                }
                collect_locals(ctx, otherwise, locals, out);
            }
            StmtKind::IfLet(name, source, yes, no, is_ok) => {
                if name != "_" {
                    if *is_ok {
                        if let Ok(Type::Result(ok, _)) = ctx.infer(source, locals, 0) {
                            declare(name, *ok, locals, out);
                        }
                    } else if let Ok(Type::Optional(inner)) =
                        ctx.infer(source, locals, 0)
                    {
                        declare(name, *inner, locals, out);
                    }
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
                let name = if name == "_" {
                    format!("discard-{pos}")
                } else {
                    name.clone()
                };
                declare(&name, var_ty, locals, out);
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
                let first = if first == "_" {
                    format!("discard-{pos}")
                } else {
                    first.clone()
                };
                let second = if second == "_" {
                    format!("discard2-{pos}")
                } else {
                    second.clone()
                };
                declare(&first, Type::Int, locals, out);
                declare(&second, second_ty, locals, out);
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
  (func $buf_put (param $buf i32) (param $pos i32) (param $ch i32) (result i32)
    local.get $buf
    i32.const 4
    i32.add
    local.get $pos
    i32.add
    local.get $ch
    i32.store8
    local.get $pos
    i32.const 1
    i32.add)
  (func $big_mul_small (param $limbs i32) (param $n i32) (param $k i64) (result i32)
    (local $i i32) (local $carry i64) (local $cur i64)
    (block $done
      (loop $each
        local.get $i
        local.get $n
        i32.ge_u
        br_if $done
        local.get $limbs
        local.get $i
        i32.const 4
        i32.mul
        i32.add
        i32.load
        i64.extend_i32_u
        local.get $k
        i64.mul
        local.get $carry
        i64.add
        local.set $cur
        local.get $limbs
        local.get $i
        i32.const 4
        i32.mul
        i32.add
        local.get $cur
        i64.const 1000000000
        i64.rem_u
        i32.wrap_i64
        i32.store
        local.get $cur
        i64.const 1000000000
        i64.div_u
        local.set $carry
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $each))
    (block $carry_done
      (loop $carry_each
        local.get $carry
        i64.eqz
        br_if $carry_done
        local.get $limbs
        local.get $n
        i32.const 4
        i32.mul
        i32.add
        local.get $carry
        i64.const 1000000000
        i64.rem_u
        i32.wrap_i64
        i32.store
        local.get $carry
        i64.const 1000000000
        i64.div_u
        local.set $carry
        local.get $n
        i32.const 1
        i32.add
        local.set $n
        br $carry_each))
    local.get $n)
  ;; Exact native float formatting: C %.15g plus ".0" appended
  ;; to a bare integer result, nan without a sign. The exact
  ;; decimal expansion comes from a base-1e9 big integer:
  ;; value = m * 2^e, so for e >= 0 the digits are m << e and
  ;; for e < 0 they are m * 5^(-e) scaled by 10^e. The first
  ;; 15 digits are rounded to nearest, ties to even, using the
  ;; 16th digit and a sticky bit over the rest, then laid out
  ;; by the %g rules (fixed for -4 <= exponent < 15, else
  ;; scientific with a signed at-least-two-digit exponent).
  (func $f64_to_str (param $x f64) (result i32)
    (local $bits i64) (local $frac i64) (local $m i64)
    (local $tmp i64) (local $pow5 i64)
    (local $sign i32) (local $exp i32) (local $e i32) (local $eorig i32)
    (local $limbs i32) (local $nlimb i32) (local $digits i32)
    (local $ndig i32) (local $sig i32) (local $out i32) (local $pos i32)
    (local $i i32) (local $limb i32) (local $div i32) (local $d i32)
    (local $started i32) (local $dexp i32) (local $slen i32)
    (local $sticky i32) (local $round i32) (local $carry i32)
    (local $doround i32) (local $k i32) (local $aexp i32)
    i32.const 64
    call $alloc
    local.set $out
    local.get $x
    i64.reinterpret_f64
    local.set $bits
    local.get $bits
    i64.const 63
    i64.shr_u
    i32.wrap_i64
    local.set $sign
    local.get $bits
    i64.const 52
    i64.shr_u
    i64.const 2047
    i64.and
    i32.wrap_i64
    local.set $exp
    local.get $bits
    i64.const 4503599627370495
    i64.and
    local.set $frac
    local.get $exp
    i32.const 2047
    i32.eq
    if
      local.get $frac
      i64.eqz
      if
        local.get $sign
        if
          local.get $out
          local.get $pos
          i32.const 45
          call $buf_put
          local.set $pos
        end
        local.get $out
        local.get $pos
        i32.const 105
        call $buf_put
        local.set $pos
        local.get $out
        local.get $pos
        i32.const 110
        call $buf_put
        local.set $pos
        local.get $out
        local.get $pos
        i32.const 102
        call $buf_put
        local.set $pos
      else
        local.get $out
        local.get $pos
        i32.const 110
        call $buf_put
        local.set $pos
        local.get $out
        local.get $pos
        i32.const 97
        call $buf_put
        local.set $pos
        local.get $out
        local.get $pos
        i32.const 110
        call $buf_put
        local.set $pos
      end
      local.get $out
      local.get $pos
      i32.store
      local.get $out
      return
    end
    local.get $exp
    i32.eqz
    local.get $frac
    i64.eqz
    i32.and
    if
      local.get $sign
      if
        local.get $out
        local.get $pos
        i32.const 45
        call $buf_put
        local.set $pos
      end
      local.get $out
      local.get $pos
      i32.const 48
      call $buf_put
      local.set $pos
      local.get $out
      local.get $pos
      i32.const 46
      call $buf_put
      local.set $pos
      local.get $out
      local.get $pos
      i32.const 48
      call $buf_put
      local.set $pos
      local.get $out
      local.get $pos
      i32.store
      local.get $out
      return
    end
    local.get $exp
    i32.eqz
    if
      local.get $frac
      local.set $m
      i32.const -1074
      local.set $e
    else
      local.get $frac
      i64.const 4503599627370496
      i64.or
      local.set $m
      local.get $exp
      i32.const 1075
      i32.sub
      local.set $e
    end
    local.get $e
    local.set $eorig
    i32.const 512
    call $alloc
    local.set $limbs
    i32.const 1024
    call $alloc
    local.set $digits
    i32.const 32
    call $alloc
    local.set $sig
    local.get $m
    local.set $tmp
    (block $init_done
      (loop $init
        local.get $tmp
        i64.eqz
        br_if $init_done
        local.get $limbs
        local.get $nlimb
        i32.const 4
        i32.mul
        i32.add
        local.get $tmp
        i64.const 1000000000
        i64.rem_u
        i32.wrap_i64
        i32.store
        local.get $tmp
        i64.const 1000000000
        i64.div_u
        local.set $tmp
        local.get $nlimb
        i32.const 1
        i32.add
        local.set $nlimb
        br $init))
    local.get $e
    i32.const 0
    i32.gt_s
    if
      (block $pow2_done
        (loop $pow2
          local.get $e
          i32.const 29
          i32.lt_s
          br_if $pow2_done
          local.get $limbs
          local.get $nlimb
          i64.const 536870912
          call $big_mul_small
          local.set $nlimb
          local.get $e
          i32.const 29
          i32.sub
          local.set $e
          br $pow2))
      local.get $e
      i32.const 0
      i32.gt_s
      if
        local.get $limbs
        local.get $nlimb
        i64.const 1
        local.get $e
        i64.extend_i32_u
        i64.shl
        call $big_mul_small
        local.set $nlimb
      end
    else
      i32.const 0
      local.get $e
      i32.sub
      local.set $k
      (block $pow5_done
        (loop $pow5_loop
          local.get $k
          i32.const 12
          i32.lt_s
          br_if $pow5_done
          local.get $limbs
          local.get $nlimb
          i64.const 244140625
          call $big_mul_small
          local.set $nlimb
          local.get $k
          i32.const 12
          i32.sub
          local.set $k
          br $pow5_loop))
      local.get $k
      i32.const 0
      i32.gt_s
      if
        i64.const 1
        local.set $pow5
        (block $pow5r_done
          (loop $pow5r
            local.get $k
            i32.eqz
            br_if $pow5r_done
            local.get $pow5
            i64.const 5
            i64.mul
            local.set $pow5
            local.get $k
            i32.const 1
            i32.sub
            local.set $k
            br $pow5r))
        local.get $limbs
        local.get $nlimb
        local.get $pow5
        call $big_mul_small
        local.set $nlimb
      end
    end
    local.get $nlimb
    i32.const 1
    i32.sub
    local.set $i
    (block $dig_done
      (loop $dig
        local.get $i
        i32.const 0
        i32.lt_s
        br_if $dig_done
        local.get $limbs
        local.get $i
        i32.const 4
        i32.mul
        i32.add
        i32.load
        local.set $limb
        i32.const 100000000
        local.set $div
        (block $div_done
          (loop $div_loop
            local.get $div
            i32.eqz
            br_if $div_done
            local.get $limb
            local.get $div
            i32.div_u
            i32.const 10
            i32.rem_u
            local.set $d
            local.get $started
            local.get $d
            i32.or
            if
              local.get $digits
              local.get $ndig
              i32.add
              local.get $d
              i32.store8
              local.get $ndig
              i32.const 1
              i32.add
              local.set $ndig
              i32.const 1
              local.set $started
            end
            local.get $div
            i32.const 10
            i32.div_u
            local.set $div
            br $div_loop))
        local.get $i
        i32.const 1
        i32.sub
        local.set $i
        br $dig))
    local.get $ndig
    i32.const 1
    i32.sub
    local.set $dexp
    local.get $eorig
    i32.const 0
    i32.lt_s
    if
      local.get $dexp
      local.get $eorig
      i32.add
      local.set $dexp
    end
    i32.const 0
    local.set $i
    (block $sig_done
      (loop $sig_loop
        local.get $i
        i32.const 15
        i32.ge_u
        br_if $sig_done
        local.get $sig
        local.get $i
        i32.add
        local.get $i
        local.get $ndig
        i32.lt_u
        if (result i32)
          local.get $digits
          local.get $i
          i32.add
          i32.load8_u
        else
          i32.const 0
        end
        i32.store8
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $sig_loop))
    local.get $ndig
    i32.const 15
    i32.gt_u
    if
      local.get $digits
      i32.const 15
      i32.add
      i32.load8_u
      local.set $round
    end
    i32.const 16
    local.set $i
    (block $sticky_done
      (loop $sticky_loop
        local.get $i
        local.get $ndig
        i32.ge_u
        br_if $sticky_done
        local.get $digits
        local.get $i
        i32.add
        i32.load8_u
        if
          i32.const 1
          local.set $sticky
        end
        local.get $i
        i32.const 1
        i32.add
        local.set $i
        br $sticky_loop))
    local.get $round
    i32.const 5
    i32.gt_u
    if
      i32.const 1
      local.set $doround
    end
    local.get $round
    i32.const 5
    i32.eq
    if
      local.get $sticky
      local.get $sig
      i32.const 14
      i32.add
      i32.load8_u
      i32.const 1
      i32.and
      i32.or
      if
        i32.const 1
        local.set $doround
      end
    end
    local.get $doround
    if
      i32.const 1
      local.set $carry
      i32.const 14
      local.set $i
      (block $round_done
        (loop $round_loop
          local.get $i
          i32.const 0
          i32.lt_s
          local.get $carry
          i32.eqz
          i32.or
          br_if $round_done
          local.get $sig
          local.get $i
          i32.add
          i32.load8_u
          i32.const 1
          i32.add
          local.set $d
          local.get $d
          i32.const 10
          i32.eq
          if
            local.get $sig
            local.get $i
            i32.add
            i32.const 0
            i32.store8
          else
            local.get $sig
            local.get $i
            i32.add
            local.get $d
            i32.store8
            i32.const 0
            local.set $carry
          end
          local.get $i
          i32.const 1
          i32.sub
          local.set $i
          br $round_loop))
      local.get $carry
      if
        local.get $sig
        i32.const 1
        i32.store8
        local.get $dexp
        i32.const 1
        i32.add
        local.set $dexp
      end
    end
    i32.const 15
    local.set $slen
    (block $trim_done
      (loop $trim
        local.get $slen
        i32.const 1
        i32.le_u
        br_if $trim_done
        local.get $sig
        local.get $slen
        i32.const 1
        i32.sub
        i32.add
        i32.load8_u
        br_if $trim_done
        local.get $slen
        i32.const 1
        i32.sub
        local.set $slen
        br $trim))
    local.get $sign
    if
      local.get $out
      local.get $pos
      i32.const 45
      call $buf_put
      local.set $pos
    end
    local.get $dexp
    i32.const -4
    i32.ge_s
    local.get $dexp
    i32.const 15
    i32.lt_s
    i32.and
    if
      local.get $dexp
      i32.const 0
      i32.ge_s
      if
        i32.const 0
        local.set $i
        (block $int_done
          (loop $int_loop
            local.get $i
            local.get $dexp
            i32.gt_s
            br_if $int_done
            local.get $out
            local.get $pos
            i32.const 48
            local.get $i
            local.get $slen
            i32.lt_u
            if (result i32)
              local.get $sig
              local.get $i
              i32.add
              i32.load8_u
            else
              i32.const 0
            end
            i32.add
            call $buf_put
            local.set $pos
            local.get $i
            i32.const 1
            i32.add
            local.set $i
            br $int_loop))
        local.get $slen
        local.get $dexp
        i32.const 1
        i32.add
        i32.gt_s
        if
          local.get $out
          local.get $pos
          i32.const 46
          call $buf_put
          local.set $pos
          local.get $dexp
          i32.const 1
          i32.add
          local.set $i
          (block $frac_done
            (loop $frac_loop
              local.get $i
              local.get $slen
              i32.ge_u
              br_if $frac_done
              local.get $out
              local.get $pos
              i32.const 48
              local.get $sig
              local.get $i
              i32.add
              i32.load8_u
              i32.add
              call $buf_put
              local.set $pos
              local.get $i
              i32.const 1
              i32.add
              local.set $i
              br $frac_loop))
        else
          local.get $out
          local.get $pos
          i32.const 46
          call $buf_put
          local.set $pos
          local.get $out
          local.get $pos
          i32.const 48
          call $buf_put
          local.set $pos
        end
      else
        local.get $out
        local.get $pos
        i32.const 48
        call $buf_put
        local.set $pos
        local.get $out
        local.get $pos
        i32.const 46
        call $buf_put
        local.set $pos
        i32.const 0
        local.set $i
        (block $zero_done
          (loop $zero_loop
            local.get $i
            i32.const -1
            local.get $dexp
            i32.sub
            i32.ge_s
            br_if $zero_done
            local.get $out
            local.get $pos
            i32.const 48
            call $buf_put
            local.set $pos
            local.get $i
            i32.const 1
            i32.add
            local.set $i
            br $zero_loop))
        i32.const 0
        local.set $i
        (block $small_done
          (loop $small_loop
            local.get $i
            local.get $slen
            i32.ge_u
            br_if $small_done
            local.get $out
            local.get $pos
            i32.const 48
            local.get $sig
            local.get $i
            i32.add
            i32.load8_u
            i32.add
            call $buf_put
            local.set $pos
            local.get $i
            i32.const 1
            i32.add
            local.set $i
            br $small_loop))
      end
    else
      local.get $out
      local.get $pos
      i32.const 48
      local.get $sig
      i32.load8_u
      i32.add
      call $buf_put
      local.set $pos
      local.get $slen
      i32.const 1
      i32.gt_u
      if
        local.get $out
        local.get $pos
        i32.const 46
        call $buf_put
        local.set $pos
        i32.const 1
        local.set $i
        (block $sci_done
          (loop $sci_loop
            local.get $i
            local.get $slen
            i32.ge_u
            br_if $sci_done
            local.get $out
            local.get $pos
            i32.const 48
            local.get $sig
            local.get $i
            i32.add
            i32.load8_u
            i32.add
            call $buf_put
            local.set $pos
            local.get $i
            i32.const 1
            i32.add
            local.set $i
            br $sci_loop))
      end
      local.get $out
      local.get $pos
      i32.const 101
      call $buf_put
      local.set $pos
      local.get $dexp
      i32.const 0
      i32.lt_s
      if
        local.get $out
        local.get $pos
        i32.const 45
        call $buf_put
        local.set $pos
        i32.const 0
        local.get $dexp
        i32.sub
        local.set $aexp
      else
        local.get $out
        local.get $pos
        i32.const 43
        call $buf_put
        local.set $pos
        local.get $dexp
        local.set $aexp
      end
      local.get $aexp
      i32.const 10
      i32.lt_u
      if
        local.get $out
        local.get $pos
        i32.const 48
        call $buf_put
        local.set $pos
      end
      local.get $aexp
      i32.const 100
      i32.ge_u
      if
        local.get $out
        local.get $pos
        i32.const 48
        local.get $aexp
        i32.const 100
        i32.div_u
        i32.add
        call $buf_put
        local.set $pos
      end
      local.get $aexp
      i32.const 10
      i32.ge_u
      if
        local.get $out
        local.get $pos
        i32.const 48
        local.get $aexp
        i32.const 10
        i32.div_u
        i32.const 10
        i32.rem_u
        i32.add
        call $buf_put
        local.set $pos
      end
      local.get $out
      local.get $pos
      i32.const 48
      local.get $aexp
      i32.const 10
      i32.rem_u
      i32.add
      call $buf_put
      local.set $pos
    end
    local.get $out
    local.get $pos
    i32.store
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
        infer_cache: RefCell::new(HashMap::new()),
        infer_level: Cell::new(false),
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
        "(module\n  (import \"env\" \"print_i64\" (func $print_i64 (param i64)))\n  (import \"env\" \"print_str\" (func $print_str (param i32 i32)))\n  (memory (export \"memory\") 16)\n  (global $heap (mut i32) (i32.const 65536))\n",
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
            .enumerate()
            .map(|(index, (name, ty))| {
                let name = if name == "_" {
                    format!("discard-param-{index}")
                } else {
                    name.clone()
                };
                Ok(format!("(param ${name} {})", wat_type(ty, &ctx)?))
            })
            .collect::<Result<_, String>>()?;
        let mut locals_map: HashMap<String, Type> = function
            .args
            .iter()
            .filter(|(name, _)| name != "_")
            .map(|(name, ty)| (name.clone(), ctx.norm(ty)))
            .collect();
        let mut local_decls: Vec<(String, Type)> = Vec::new();
        collect_locals(&ctx, &function.body, &mut locals_map, &mut local_decls);
        let mut emitter = Emitter {
            ctx: &ctx,
            locals: function
                .args
                .iter()
                .filter(|(name, _)| name != "_")
                .map(|(name, ty)| (name.clone(), ctx.norm(ty)))
                .collect(),
            out: String::new(),
            depth: 2,
            literals: Vec::new(),
            next_addr,
            temps: Vec::new(),
            loops: Vec::new(),
            loop_seq: 0,
            label_seq: 0,
            ret: ret.clone(),
            chain_stack: HashSet::new(),
            chain_types: HashMap::new(),
            chain_level: false,
            renames: HashMap::new(),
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
