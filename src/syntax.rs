//! Gwejh Code syntax. All source positions are byte offsets in the original UTF-8 input.

use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct Error {
    pub pos: usize,
    pub code: &'static str,
    pub msg: String,
}

impl Error {
    pub fn new(pos: usize, code: &'static str, msg: impl Into<String>) -> Self {
        Self {
            pos,
            code,
            msg: msg.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Int,
    Float,
    Bool,
    Str,
    Bytes,
    Array(Box<Type>),
    /// A named `record` declaration, e.g. `Jid`.
    Record(String),
    /// A map with string keys: `{str: T}`.
    Map(Box<Type>),
    /// `T?`: either a T or `none` (represented as a 0/1-element array).
    Optional(Box<Type>),
    /// `(int, str)`: fixed-size heterogeneous value.
    Tuple(Vec<Type>),
    /// A named `enum` declaration; values are distinct from plain int.
    Enum(String),
    /// `fn(int, str) -> bool`: a top-level function or lambda value.
    Func(Vec<Type>, Box<Type>),
    /// `T!` = Result(T, str); `(T, E)!` = Result(T, E).
    Result(Box<Type>, Box<Type>),
    /// `ptr` / `ptr[T]`: opaque C pointer for FFI.
    Ptr(Box<Type>),
    Void,
}

#[derive(Clone, Debug)]
pub struct RecordDecl {
    pub name: String,
    /// Generic type parameters: `record Box[T] { value: T }`.
    pub type_params: Vec<String>,
    pub fields: Vec<(String, Type)>,
    pub defaults: Vec<Option<Expr>>,
    pub methods: Vec<String>,
    /// `record Dog extends Animal { ... }`
    pub parent: Option<String>,
    /// `record Dog implements Speaker, Greeter { ... }`
    pub interfaces: Vec<String>,
    /// Declared with `interface` or `trait`: no fields, method
    /// signatures, and (trait) default method bodies.
    pub is_interface: bool,
    pub is_trait: bool,
    pub pos: usize,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub variants: Vec<String>,
    pub pos: usize,
}

#[derive(Clone, Debug)]
pub struct ConstDecl {
    pub name: String,
    pub ty: Option<Type>,
    pub value: Expr,
    pub pos: usize,
}

/// A compile-time constant value; `const` declarations are inlined at
/// every use, so they cost no call and no storage at runtime.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

impl ConstValue {
    pub fn ty(&self) -> Type {
        match self {
            ConstValue::Int(_) => Type::Int,
            ConstValue::Float(_) => Type::Float,
            ConstValue::Bool(_) => Type::Bool,
            ConstValue::Str(_) => Type::Str,
        }
    }
}

/// `extern "m" fn sqrt(x: float) -> float` — a C function from a
/// system library (no lib name = libc). Only int/float/bool/str
/// parameters and int/float/bool/str/void returns; see README (FFI).
#[derive(Clone, Debug)]
pub struct ExternDecl {
    pub name: String,
    pub lib: Option<String>,
    pub args: Vec<(String, Type)>,
    pub ret: Type,
    /// `extern fn printf(fmt: str, ...) -> int`
    pub variadic: bool,
    pub pos: usize,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    /// Generic type parameters: `fn identity[T](x: T) -> T`.
    pub type_params: Vec<String>,
    pub args: Vec<(String, Type)>,
    /// Parallel to `args`: default expression per parameter, if any.
    pub defaults: Vec<Option<Expr>>,
    /// Last parameter is `...name: T`; inside the body it is `[T]`.
    pub variadic: bool,
    pub ret: Option<Type>,
    pub body: Vec<Stmt>,
    pub is_async: bool,
    /// `fn load() needs fs, clock -> str`
    pub needs: Vec<String>,
    pub pos: usize,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub pos: usize,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let(String, Option<Type>, Expr),
    /// Target is a variable, record field, or map index. The optional
    /// operator is a compound assignment (`+`, `<<`, ...) without `=`.
    Assign(Expr, Option<String>, Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    For(String, Expr, Vec<Stmt>),
    ForPair(String, String, Expr, Vec<Stmt>),
    Break,
    Continue,
    Match(Expr, Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>),
    /// `let [a, b] = xs`, `let {user, device} = jid`, `let (a, b) = pair`.
    LetPattern(Vec<String>, bool, Expr),
    /// `if let x = optional { ... } else { ... }`; bool=true is `if ok`.
    IfLet(String, Expr, Vec<Stmt>, Vec<Stmt>, bool),
    Return(Option<Expr>),
    Expr(Expr),
    /// `throw expr` — raise an exception carrying any value.
    Throw(Expr),
    /// `try { ... } catch (e [: type]) { ... } [finally { ... }]`
    TryCatch(Vec<Stmt>, String, Option<Type>, Vec<Stmt>, Vec<Stmt>),
    /// `provide fs, clock { ... }`
    Provide(Vec<String>, Vec<Stmt>),
}

/// A binding match pattern: `case some(v)`, `case ok(v)`, or
/// `case err(e)`, where the single argument is the name bound
/// in the case body (`_` binds nothing). The parser keeps the
/// pattern as a call expression; every checker and backend
/// recognises this shape in case position only, so `some(...)`
/// stays unknown elsewhere and `ok(x)` / `err(x)` keep their
/// constructor meaning in every other position (including a
/// case whose argument is not a bare name, as in `case ok(7)`).
/// Returns the constructor name, the bound name, and its pos.
pub fn match_binding(pattern: &Expr) -> Option<(&str, &str, usize)> {
    let ExprKind::Call(name, args) = &pattern.kind else {
        return None;
    };
    if !matches!(name.as_str(), "some" | "ok" | "err") || args.len() != 1 {
        return None;
    }
    let ExprKind::Var(bound) = &args[0].kind else {
        return None;
    };
    Some((name.as_str(), bound.as_str(), args[0].pos))
}

pub struct Expr {
    pub kind: ExprKind,
    pub pos: usize,
}

pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Var(String),
    Array(Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Field(Box<Expr>, String),
    Await(Box<Expr>),
    Move(Box<Expr>),
    Borrow(Box<Expr>),
    /// `Name{field: value, ...}`; every declared field exactly once.
    Record(String, Vec<(String, Expr)>),
    /// `{"key": value, ...}`; an empty literal needs a known map type.
    Map(Vec<(Expr, Expr)>),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Choose(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    CallExpr(Box<Expr>, Vec<Expr>),
    MethodCall(Box<Expr>, String, Vec<Expr>, bool),
    OptField(Box<Expr>, String),
    Spread(Box<Expr>),
    Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    Tuple(Vec<Expr>),
    // The parser keeps `none` as Var("none") so user code can shadow
    // it with a local or const named `none`. Checker, emit, and wasm
    // still match this variant, so it stays until those arms go;
    // removing it here alone would force an emit.rs edit.
    #[allow(dead_code)]
    NoneLit,
    Template(Vec<Expr>),
    Comprehension(Box<Expr>, String, Box<Expr>, Option<Box<Expr>>),
    Try(Box<Expr>),
    Reduce(String, Box<Expr>, String, Box<Expr>, Option<Box<Expr>>),
}

// A flat chain (a + a + ..., a.b.c..., f()()()...) is a left-deep
// tree whose depth is the chain length, not nesting. Clone, Debug,
// and Drop therefore walk it with an explicit heap stack instead of
// recursing, so a long chain costs linear heap and constant call
// stack. Debug stays shallow for the same reason: printing a whole
// chain tree would be quadratic in the chain length.
impl std::fmt::Debug for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Expr({:?}@{})", self.kind, self.pos)
    }
}

impl std::fmt::Debug for ExprKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            ExprKind::Int(_) => "Int",
            ExprKind::Float(_) => "Float",
            ExprKind::Bool(_) => "Bool",
            ExprKind::Str(_) => "Str",
            ExprKind::Var(_) => "Var",
            ExprKind::Array(_) => "Array",
            ExprKind::Index(..) => "Index",
            ExprKind::Field(..) => "Field",
            ExprKind::Await(_) => "Await",
            ExprKind::Move(_) => "Move",
            ExprKind::Borrow(_) => "Borrow",
            ExprKind::Record(..) => "Record",
            ExprKind::Map(_) => "Map",
            ExprKind::Unary(..) => "Unary",
            ExprKind::Binary(..) => "Binary",
            ExprKind::Choose(..) => "Choose",
            ExprKind::Call(..) => "Call",
            ExprKind::CallExpr(..) => "CallExpr",
            ExprKind::MethodCall(..) => "MethodCall",
            ExprKind::OptField(..) => "OptField",
            ExprKind::Spread(_) => "Spread",
            ExprKind::Slice(..) => "Slice",
            ExprKind::Tuple(_) => "Tuple",
            ExprKind::NoneLit => "NoneLit",
            ExprKind::Template(_) => "Template",
            ExprKind::Comprehension(..) => "Comprehension",
            ExprKind::Try(_) => "Try",
            ExprKind::Reduce(..) => "Reduce",
        };
        f.write_str(name)
    }
}

/// Child expressions of `e`, in source order, appended to `out`.
/// Shared by every pass that walks an expression tree with an
/// explicit stack so flat chains do not recurse.
pub fn expr_children<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match &e.kind {
        ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Template(items) => {
            out.extend(items.iter());
        }
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
            out.push(a);
            out.push(b);
        }
        ExprKind::Choose(a, b, c) => {
            out.push(a);
            out.push(b);
            out.push(c);
        }
        ExprKind::Unary(_, a)
        | ExprKind::Field(a, _)
        | ExprKind::OptField(a, _)
        | ExprKind::Spread(a)
        | ExprKind::Try(a)
        | ExprKind::Await(a)
        | ExprKind::Move(a)
        | ExprKind::Borrow(a) => out.push(a),
        ExprKind::Call(_, args) => out.extend(args.iter()),
        ExprKind::CallExpr(f, args) | ExprKind::MethodCall(f, _, args, _) => {
            out.push(f);
            out.extend(args.iter());
        }
        ExprKind::Record(_, fields) => out.extend(fields.iter().map(|(_, v)| v)),
        ExprKind::Map(entries) => {
            for (k, v) in entries {
                out.push(k);
                out.push(v);
            }
        }
        ExprKind::Slice(a, b, c) => {
            out.push(a);
            if let Some(b) = b {
                out.push(b);
            }
            if let Some(c) = c {
                out.push(c);
            }
        }
        ExprKind::Reduce(_, proj, _, source, pred)
        | ExprKind::Comprehension(proj, _, source, pred) => {
            out.push(proj);
            out.push(source);
            if let Some(pred) = pred {
                out.push(pred);
            }
        }
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Var(_)
        | ExprKind::NoneLit => {}
    }
}

/// Mutable child expressions of `e`, in source order.
pub fn expr_children_mut<'a>(e: &'a mut Expr, out: &mut Vec<&'a mut Expr>) {
    match &mut e.kind {
        ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Template(items) => {
            out.extend(items.iter_mut());
        }
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
            out.push(a);
            out.push(b);
        }
        ExprKind::Choose(a, b, c) => {
            out.push(a);
            out.push(b);
            out.push(c);
        }
        ExprKind::Unary(_, a)
        | ExprKind::Field(a, _)
        | ExprKind::OptField(a, _)
        | ExprKind::Spread(a)
        | ExprKind::Try(a)
        | ExprKind::Await(a)
        | ExprKind::Move(a)
        | ExprKind::Borrow(a) => out.push(a),
        ExprKind::Call(_, args) => out.extend(args.iter_mut()),
        ExprKind::CallExpr(f, args) | ExprKind::MethodCall(f, _, args, _) => {
            out.push(f);
            out.extend(args.iter_mut());
        }
        ExprKind::Record(_, fields) => out.extend(fields.iter_mut().map(|(_, v)| v)),
        ExprKind::Map(entries) => {
            for (k, v) in entries {
                out.push(k);
                out.push(v);
            }
        }
        ExprKind::Slice(a, b, c) => {
            out.push(a);
            if let Some(b) = b {
                out.push(b);
            }
            if let Some(c) = c {
                out.push(c);
            }
        }
        ExprKind::Reduce(_, proj, _, source, pred)
        | ExprKind::Comprehension(proj, _, source, pred) => {
            out.push(proj);
            out.push(source);
            if let Some(pred) = pred {
                out.push(pred);
            }
        }
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Var(_)
        | ExprKind::NoneLit => {}
    }
}


/// Preorder walk with an explicit stack, children in source
/// order. Flat chains are left-deep trees, so no pass may walk
/// an expression by recursion.
pub fn walk_expr_preorder<'a>(root: &'a Expr, visit: &mut impl FnMut(&'a Expr)) {
    let mut stack: Vec<&'a Expr> = vec![root];
    let mut kids: Vec<&'a Expr> = Vec::new();
    while let Some(node) = stack.pop() {
        visit(node);
        kids.clear();
        expr_children(node, &mut kids);
        stack.extend(kids.iter().rev());
    }
}

/// Spine length at which a pass folds a flat chain iteratively
/// instead of recursing one level at a time. Short chains keep
/// the exact recursive path and diagnostics.
pub const CHAIN_FOLD_MIN: usize = 32;

/// A ?? chain is right-deep: levels top-down, operands left
/// to right (one more than levels). None when top is not ??.
pub fn coalesce_chain(top: &Expr) -> Option<(Vec<&Expr>, Vec<&Expr>)> {
    if !matches!(&top.kind, ExprKind::Binary(op, _, _) if op == "??") {
        return None;
    }
    let mut levels = Vec::new();
    let mut operands = Vec::new();
    let mut cur = top;
    while let ExprKind::Binary(op, left, right) = &cur.kind {
        if op != "??" {
            break;
        }
        levels.push(cur);
        operands.push(&**left);
        cur = right;
    }
    operands.push(cur);
    Some((levels, operands))
}

/// The left spine of a flat chain: binary operators, postfix
/// index/slice/field/method/value-call, and a named call whose
/// first argument continues the chain (a pipe, or a call applied
/// to a chain result). Returns the levels from the bottom up
/// plus the bottom operand, which is not itself a spine level.
/// Right operands, index expressions, and later call arguments
/// are not on the spine: they are nested contexts, bounded by
/// the parser depth limit, and each folds its own chain.
pub fn chain_spine<'a>(top: &'a Expr) -> (Vec<&'a Expr>, &'a Expr) {
    let mut levels = Vec::new();
    let mut cur = top;
    loop {
        let left = match &cur.kind {
            ExprKind::Binary(_, left, _)
            | ExprKind::Index(left, _)
            | ExprKind::Slice(left, _, _)
            | ExprKind::Field(left, _)
            | ExprKind::OptField(left, _)
            | ExprKind::MethodCall(left, _, _, _)
            | ExprKind::CallExpr(left, _) => Some(&**left),
            ExprKind::Call(_, args) if !args.is_empty() => Some(&args[0]),
            _ => None,
        };
        match left {
            Some(left) => {
                levels.push(cur);
                cur = left;
            }
            None => break,
        }
    }
    levels.reverse();
    (levels, cur)
}

impl Clone for Expr {
    fn clone(&self) -> Expr {
        // Postorder with an explicit stack: (node, children done).
        // Cloned children collect on `done` in source order.
        let mut stack: Vec<(&Expr, bool)> = vec![(self, false)];
        let mut done: Vec<Expr> = Vec::new();
        while let Some((node, expanded)) = stack.pop() {
            if !expanded {
                stack.push((node, true));
                let mut kids = Vec::new();
                expr_children(node, &mut kids);
                for kid in kids.into_iter().rev() {
                    stack.push((kid, false));
                }
                continue;
            }
            let mut kids = Vec::new();
            expr_children(node, &mut kids);
            let cloned: Vec<Expr> = done.split_off(done.len() - kids.len());
            let mut cloned: std::collections::VecDeque<Expr> = cloned.into();
            let take = |cloned: &mut std::collections::VecDeque<Expr>| {
                Box::new(cloned.pop_front().expect("cloned child"))
            };
            let kind = match &node.kind {
                ExprKind::Int(v) => ExprKind::Int(*v),
                ExprKind::Float(v) => ExprKind::Float(*v),
                ExprKind::Bool(v) => ExprKind::Bool(*v),
                ExprKind::Str(v) => ExprKind::Str(v.clone()),
                ExprKind::Var(v) => ExprKind::Var(v.clone()),
                ExprKind::NoneLit => ExprKind::NoneLit,
                ExprKind::Array(_) => ExprKind::Array(cloned.into()),
                ExprKind::Tuple(_) => ExprKind::Tuple(cloned.into()),
                ExprKind::Template(_) => ExprKind::Template(cloned.into()),
                ExprKind::Index(..) => {
                    let a = take(&mut cloned);
                    ExprKind::Index(a, take(&mut cloned))
                }
                ExprKind::Binary(op, ..) => {
                    let a = take(&mut cloned);
                    ExprKind::Binary(op.clone(), a, take(&mut cloned))
                }
                ExprKind::Choose(..) => {
                    let a = take(&mut cloned);
                    let b = take(&mut cloned);
                    ExprKind::Choose(a, b, take(&mut cloned))
                }
                ExprKind::Unary(op, _) => ExprKind::Unary(op.clone(), take(&mut cloned)),
                ExprKind::Field(_, field) => {
                    ExprKind::Field(take(&mut cloned), field.clone())
                }
                ExprKind::OptField(_, field) => {
                    ExprKind::OptField(take(&mut cloned), field.clone())
                }
                ExprKind::Spread(_) => ExprKind::Spread(take(&mut cloned)),
                ExprKind::Try(_) => ExprKind::Try(take(&mut cloned)),
                ExprKind::Await(_) => ExprKind::Await(take(&mut cloned)),
                ExprKind::Move(_) => ExprKind::Move(take(&mut cloned)),
                ExprKind::Borrow(_) => ExprKind::Borrow(take(&mut cloned)),
                ExprKind::Call(name, _) => ExprKind::Call(name.clone(), cloned.into()),
                ExprKind::CallExpr(..) => {
                    let f = take(&mut cloned);
                    ExprKind::CallExpr(f, cloned.into())
                }
                ExprKind::MethodCall(_, method, _, optional) => {
                    let f = take(&mut cloned);
                    ExprKind::MethodCall(f, method.clone(), cloned.into(), *optional)
                }
                ExprKind::Record(name, fields) => ExprKind::Record(
                    name.clone(),
                    fields
                        .iter()
                        .map(|(field, _)| field.clone())
                        .zip(cloned)
                        .collect(),
                ),
                ExprKind::Map(_) => {
                    let mut entries = Vec::with_capacity(cloned.len() / 2);
                    let mut iter = cloned.into_iter();
                    while let (Some(k), Some(v)) = (iter.next(), iter.next()) {
                        entries.push((k, v));
                    }
                    ExprKind::Map(entries)
                }
                ExprKind::Slice(_, start, end) => {
                    let a = take(&mut cloned);
                    let start = start.as_ref().map(|_| take(&mut cloned));
                    let end = end.as_ref().map(|_| take(&mut cloned));
                    ExprKind::Slice(a, start, end)
                }
                ExprKind::Comprehension(_, var, _, pred) => {
                    let proj = take(&mut cloned);
                    let source = take(&mut cloned);
                    let pred = pred.as_ref().map(|_| take(&mut cloned));
                    ExprKind::Comprehension(proj, var.clone(), source, pred)
                }
                ExprKind::Reduce(name, _, var, _, pred) => {
                    let proj = take(&mut cloned);
                    let source = take(&mut cloned);
                    let pred = pred.as_ref().map(|_| take(&mut cloned));
                    ExprKind::Reduce(name.clone(), proj, var.clone(), source, pred)
                }
            };
            done.push(Expr { kind, pos: node.pos });
        }
        done.pop().expect("clone of one expression")
    }
}

impl Drop for Expr {
    fn drop(&mut self) {
        // Dismantle with a worklist: each child is detached (its
        // kind replaced by a leaf) before it drops, so dropping a
        // left-deep chain never recurses.
        let mut work: Vec<ExprKind> =
            vec![std::mem::replace(&mut self.kind, ExprKind::NoneLit)];
        while let Some(kind) = work.pop() {
            let detach = |work: &mut Vec<ExprKind>, mut child: Expr| {
                work.push(std::mem::replace(&mut child.kind, ExprKind::NoneLit));
            };
            match kind {
                ExprKind::Array(items)
                | ExprKind::Tuple(items)
                | ExprKind::Template(items)
                | ExprKind::Call(_, items) => {
                    for item in items {
                        detach(&mut work, item);
                    }
                }
                ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
                    detach(&mut work, *a);
                    detach(&mut work, *b);
                }
                ExprKind::Choose(a, b, c) => {
                    detach(&mut work, *a);
                    detach(&mut work, *b);
                    detach(&mut work, *c);
                }
                ExprKind::Unary(_, a)
                | ExprKind::Field(a, _)
                | ExprKind::OptField(a, _)
                | ExprKind::Spread(a)
                | ExprKind::Try(a)
                | ExprKind::Await(a)
                | ExprKind::Move(a)
                | ExprKind::Borrow(a) => detach(&mut work, *a),
                ExprKind::CallExpr(f, args) | ExprKind::MethodCall(f, _, args, _) => {
                    detach(&mut work, *f);
                    for arg in args {
                        detach(&mut work, arg);
                    }
                }
                ExprKind::Record(_, fields) => {
                    for (_, value) in fields {
                        detach(&mut work, value);
                    }
                }
                ExprKind::Map(entries) => {
                    for (k, v) in entries {
                        detach(&mut work, k);
                        detach(&mut work, v);
                    }
                }
                ExprKind::Slice(a, b, c) => {
                    detach(&mut work, *a);
                    if let Some(b) = b {
                        detach(&mut work, *b);
                    }
                    if let Some(c) = c {
                        detach(&mut work, *c);
                    }
                }
                ExprKind::Reduce(_, proj, _, source, pred)
                | ExprKind::Comprehension(proj, _, source, pred) => {
                    detach(&mut work, *proj);
                    detach(&mut work, *source);
                    if let Some(pred) = pred {
                        detach(&mut work, *pred);
                    }
                }
                ExprKind::Int(_)
                | ExprKind::Float(_)
                | ExprKind::Bool(_)
                | ExprKind::Str(_)
                | ExprKind::Var(_)
                | ExprKind::NoneLit => {}
            }
        }
    }
}

#[derive(Debug, Clone)]
enum Kind<'a> {
    Fixed(&'a str), // Keywords, operators and punctuation.
    Name(&'a str),
    Number(&'a str),
    Str(String),
    End,
}

#[derive(Debug)]
#[derive(Clone)]
struct Token<'a> {
    kind: Kind<'a>,
    pos: usize,
}

fn string(chars: &mut impl Iterator<Item = (usize, char)>, start: usize) -> Result<String, Error> {
    let mut value = String::new();
    while let Some((pos, c)) = chars.next() {
        match c {
            '"' => return Ok(value),
            '\\' => value.push(match chars.next() {
                Some((_, 'n')) => '\n',
                Some((_, 'r')) => '\r',
                Some((_, 't')) => '\t',
                Some((_, '0')) => '\0',
                Some((_, '"')) => '"',
                Some((_, '\\')) => '\\',
                Some((_, other)) => {
                    return Err(Error::new(
                        pos,
                        "E_LEX",
                        format!("unknown escape `\\{other}`"),
                    ))
                }
                None => break,
            }),
            _ => value.push(c),
        }
    }
    Err(Error::new(start, "E_LEX", "unterminated string"))
}

fn lex(source: &str) -> Result<VecDeque<Token<'_>>, Error> {
    let mut tokens = VecDeque::new();
    let mut chars = source.char_indices().peekable();
    while let Some((pos, c)) = chars.next() {
        let kind = match c {
            c if c.is_whitespace() => continue,
            '/' if matches!(chars.peek(), Some((_, '/'))) => {
                for (_, c) in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                continue;
            }
            '"' => Kind::Str(string(&mut chars, pos)?),
            '0'..='9' => {
                if c == '0' && matches!(chars.peek(), Some((_, 'x' | 'X'))) {
                    chars.next();
                    while matches!(chars.peek(), Some((_, c)) if c.is_ascii_hexdigit() || *c == '_') {
                        chars.next();
                    }
                } else if c == '0' && matches!(chars.peek(), Some((_, 'o' | 'O'))) {
                    chars.next();
                    while matches!(chars.peek(), Some((_, c)) if ('0'..='7').contains(c) || *c == '_') {
                        chars.next();
                    }
                } else {
                    // Decimal integer or float: digits, optional `.digits`,
                    // optional exponent. A `.` only joins the number when a
                    // digit follows, so `1.user` stays a field access.
                    let bytes = source.as_bytes();
                    let mut i = pos;
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                        i += 1;
                    }
                    if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                        i += 1;
                        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                            i += 1;
                        }
                    }
                    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                        let mut j = i + 1;
                        if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
                            j += 1;
                        }
                        if j < bytes.len() && bytes[j].is_ascii_digit() {
                            i = j;
                            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                                i += 1;
                            }
                        }
                    }
                    while matches!(chars.peek(), Some((at, _)) if *at < i) {
                        chars.next();
                    }
                }
                let end = chars.peek().map_or(source.len(), |&(i, _)| i);
                Kind::Number(&source[pos..end])
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                while matches!(chars.peek(), Some((_, c)) if c.is_ascii_alphanumeric() || *c == '_')
                {
                    chars.next();
                }
                let end = chars.peek().map_or(source.len(), |&(i, _)| i);
                let word = &source[pos..end];
                match word {
                    "fn" | "let" | "const" | "extern" | "if" | "else" | "while" | "for" | "in" | "return"
                    | "true" | "false" | "import" | "break" | "continue" | "match" | "case"
                    => Kind::Fixed(word),
                    _ => Kind::Name(word),
                }
            }
            '.' if source.get(pos..pos + 3) == Some("...") => {
                chars.next();
                chars.next();
                Kind::Fixed("...")
            }
            _ => match source.get(pos..pos + 2) {
                Some(
                    op @ ("->" | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "+=" | "-=" | "*="
                    | "/=" | "%=" | "<<" | ">>" | "&=" | "|=" | "^=" | "|>" | "??" | "?."),
                ) => {
                    chars.next();
                    Kind::Fixed(op)
                }
                _ if "(){}[],:;?=!<>+-*/%&|^~.".contains(c) => Kind::Fixed(&source[pos..pos + 1]),
                _ => {
                    return Err(Error::new(
                        pos,
                        "E_LEX",
                        format!("unexpected character `{c}`"),
                    ))
                }
            },
        };
        tokens.push_back(Token { kind, pos });
    }
    tokens.push_back(Token {
        kind: Kind::End,
        pos: source.len(),
    });
    Ok(tokens)
}

pub struct Import {
    pub path: String,
    pub pos: usize,
}

pub struct Module {
    pub imports: Vec<Import>,
    pub records: Vec<RecordDecl>,
    pub enums: Vec<EnumDecl>,
    pub consts: Vec<ConstDecl>,
    pub externs: Vec<ExternDecl>,
    pub functions: Vec<Function>,
    pub top_level: bool,
    /// The `main` in `functions` was synthesized from top-level
    /// statements (or an empty file), not written by the user.
    pub synthetic_main: bool,
}

#[cfg(test)]
pub fn parse(source: &str) -> Result<Vec<Function>, Error> {
    Ok(parse_module(source)?.functions)
}

pub fn parse_module(source: &str) -> Result<Module, Error> {
    let mut parser = Parser {
        source,
        lambdas: Vec::new(),
        lambda_count: 0,
        tokens: lex(source)?,
        depth: 0,
    };
    let mut functions = Vec::new();
    let mut records = Vec::new();
    let mut enums = Vec::new();
    let mut consts = Vec::new();
    let mut externs = Vec::new();
    let mut imports = Vec::new();
    let mut top = Vec::new();
    let mut has_main = false;
    while !matches!(parser.tokens[0].kind, Kind::End) {
        if parser.eat(";") {
            continue;
        }
        let pos = parser.pos();
        if parser.eat("import") {
            match parser.tokens.pop_front() {
                Some(Token { kind: Kind::Str(path), .. }) => imports.push(Import { path, pos }),
                _ => return Err(Error::new(pos, "E_PARSE", "import needs a string path")),
            }
        } else if parser.at("extern") {
            externs.push(parser.extern_decl()?);
        } else if parser.at("const") {
            consts.push(parser.const_decl()?);
        } else if parser.at_enum_decl() {
            enums.push(parser.enum_decl()?);
        } else if parser.at_interface_decl() {
            let (decl, methods) = parser.interface_decl()?;
            records.push(decl);
            functions.extend(methods);
        } else if parser.at_record_decl() {
            let (decl, methods) = parser.record_decl()?;
            records.push(decl);
            functions.extend(methods);
        } else if parser.at("fn")
            || (matches!(parser.tokens[0].kind, Kind::Name("async"))
                && matches!(parser.tokens.get(1).map(|t| &t.kind), Some(Kind::Fixed("fn"))))
        {
            let function = parser.function()?;
            has_main |= function.name == "main";
            functions.push(function);
        } else {
            top.push(parser.statement()?);
        }
        if has_main && !top.is_empty() {
            return Err(Error::new(
                pos,
                "E_MAIN",
                "use either top-level statements or `fn main`, not both",
            ));
        }
    }
    let top_level = !top.is_empty();
    let synthetic_main = top_level || functions.is_empty();
    if synthetic_main {
        functions.push(Function {
            name: "main".into(),
            type_params: Vec::new(),
            args: Vec::new(),
            defaults: Vec::new(),
            variadic: false,
            ret: None,
            pos: top.first().map_or(0, |stmt| stmt.pos),
            body: top,
            is_async: false,
            needs: Vec::new(),
        });
    }
    functions.extend(parser.lambdas);
    Ok(Module { imports, records, enums, consts, externs, functions, top_level, synthetic_main })
}

const MAX_DEPTH: usize = 48;
// There is no expression-height limit: a flat chain (binary
// operators, postfix call/index/field, string concatenation,
// pipes) is parsed iteratively into a left-deep tree, and every
// later pass walks that spine iteratively, so chain length costs
// linear heap and constant call stack. MAX_DEPTH still bounds
// true nesting (parentheses, nested call arguments, blocks,
// types, unary/ternary nesting), which is recursive descent.

struct Parser<'a> {
    source: &'a str,
    lambdas: Vec<Function>,
    lambda_count: usize,
    // A trailing End token makes lookahead safe, even after a final identifier.
    tokens: VecDeque<Token<'a>>,
    depth: usize,
}

pub fn shift_expr_pos(e: &mut Expr, base: usize) {
    // Explicit stack: a template fragment can hold a long flat
    // chain, whose tree is as deep as the chain is long.
    let mut stack: Vec<&mut Expr> = vec![e];
    while let Some(node) = stack.pop() {
        node.pos += base;
        expr_children_mut(node, &mut stack);
    }
}

pub fn shift_stmt_pos(s: &mut Stmt, base: usize) {
    s.pos += base;
    match &mut s.kind {
        StmtKind::Let(_, _, e) | StmtKind::Expr(e) | StmtKind::While(e, _) => shift_expr_pos(e, base),
        StmtKind::Assign(a, _, b) => { shift_expr_pos(a, base); shift_expr_pos(b, base); }
        StmtKind::If(e, yes, no) => {
            shift_expr_pos(e, base);
            yes.iter_mut().for_each(|s| shift_stmt_pos(s, base));
            no.iter_mut().for_each(|s| shift_stmt_pos(s, base));
        }
        StmtKind::For(_, e, body) | StmtKind::ForPair(_, _, e, body) => {
            shift_expr_pos(e, base);
            body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
        }
        StmtKind::Match(e, cases, otherwise) => {
            shift_expr_pos(e, base);
            for (pattern, body) in cases {
                shift_expr_pos(pattern, base);
                body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
            }
            otherwise.iter_mut().for_each(|s| shift_stmt_pos(s, base));
        }
        StmtKind::LetPattern(_, _, e) => shift_expr_pos(e, base),
        StmtKind::IfLet(_, e, yes, no, _) => {
            shift_expr_pos(e, base);
            yes.iter_mut().for_each(|s| shift_stmt_pos(s, base));
            no.iter_mut().for_each(|s| shift_stmt_pos(s, base));
        }
        StmtKind::Return(Some(e)) | StmtKind::Throw(e) => shift_expr_pos(e, base),
        StmtKind::TryCatch(body, _, _, catch_body, finally_body) => {
            body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
            catch_body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
            finally_body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
        }
        StmtKind::Provide(_, body) => {
            body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
        }
        StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
    }
    if let StmtKind::While(_, body) = &mut s.kind {
        body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
    }
}

pub fn shift_function_pos(f: &mut Function, base: usize) {
    f.pos += base;
    for d in f.defaults.iter_mut().flatten() { shift_expr_pos(d, base); }
    f.body.iter_mut().for_each(|s| shift_stmt_pos(s, base));
}

impl<'a> Parser<'a> {
    fn pos(&self) -> usize {
        self.tokens[0].pos
    }

    fn error(&self, msg: impl Into<String>) -> Error {
        Error::new(self.pos(), "E_PARSE", msg)
    }

    fn at(&self, text: &str) -> bool {
        matches!(self.tokens[0].kind, Kind::Fixed(s) if s == text)
    }

    fn eat(&mut self, text: &str) -> bool {
        if !self.at(text) {
            return false;
        }
        self.tokens.pop_front();
        true
    }

    fn eat_name(&mut self, text: &str) -> bool {
        if matches!(self.tokens[0].kind, Kind::Name(s) if s == text) {
            self.tokens.pop_front();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, text: &str) -> Result<(), Error> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.error(format!("expected `{text}`")))
        }
    }

    fn name(&mut self) -> Result<String, Error> {
        if let Kind::Name(name) = self.tokens[0].kind {
            self.tokens.pop_front();
            Ok(name.into())
        } else {
            Err(self.error("expected a name"))
        }
    }

    // Limit recursive descent before malformed, deeply nested input exhausts the stack.
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("too much nesting"));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn ty(&mut self) -> Result<Type, Error> {
        let base = if self.eat("[") {
            let element = self.nested(Self::ty)?;
            self.expect("]")?;
            Type::Array(Box::new(element))
        } else if self.eat("{") {
            if !matches!(self.tokens[0].kind, Kind::Name("str")) {
                return Err(self.error("map key type must be str, as in {str: int}"));
            }
            self.tokens.pop_front();
            self.expect(":")?;
            let value = self.nested(Self::ty)?;
            self.expect("}")?;
            Type::Map(Box::new(value))
        } else if self.eat("(") {
            let mut items = Vec::new();
            while !self.eat(")") {
                items.push(self.nested(Self::ty)?);
                if !self.eat(",") { self.expect(")")?; break; }
            }
            if items.len() < 2 { return Err(self.error("tuple type needs at least two types, as in (int, str)")); }
            Type::Tuple(items)
        } else if matches!(self.tokens[0].kind, Kind::Fixed("fn")) {
            self.tokens.pop_front();
            self.expect("(")?;
            let mut params = Vec::new();
            while !self.eat(")") {
                params.push(self.nested(Self::ty)?);
                if !self.eat(",") { self.expect(")")?; break; }
            }
            self.expect("->")?;
            let ret = self.nested(Self::ty)?;
            Type::Func(params, Box::new(ret))
        } else {
            let ty = match self.tokens[0].kind {
                Kind::Name("int") => Type::Int,
                Kind::Name("float") => Type::Float,
                Kind::Name("bool") => Type::Bool,
                Kind::Name("str") => Type::Str,
                Kind::Name("bytes") => Type::Bytes,
                Kind::Name("void") => Type::Void,
                Kind::Name("ptr") => Type::Ptr(Box::new(Type::Void)),
                Kind::Name(name) => Type::Record(name.into()),
                _ => return Err(self.error("expected type: int, float, bool, str, bytes, [type], {str: type}, (type, type), fn(type) -> type, type?, a record/enum name or void")),
            };
            self.tokens.pop_front();
            if matches!(ty, Type::Ptr(_)) && self.eat("[") {
                let inner = self.nested(Self::ty)?;
                self.expect("]")?;
                Type::Ptr(Box::new(inner))
            } else if let Type::Record(name) = &ty {
                if self.eat("[") {
                    let mut args = Vec::new();
                    loop {
                        args.push(dump_type(&self.nested(Self::ty)?));
                        if !self.eat(",") { self.expect("]")?; break; }
                    }
                    Type::Record(format!("{name}[{}]", args.join(",")))
                } else {
                    ty
                }
            } else {
                ty
            }
        };
        if self.eat("?") {
            if matches!(base, Type::Void | Type::Optional(_)) {
                return Err(self.error("optional type cannot wrap void or another optional"));
            }
            return Ok(Type::Optional(Box::new(base)));
        }
        if self.eat("!") {
            return Ok(match base {
                Type::Tuple(mut items) if items.len() == 2 => {
                    let err = items.pop().unwrap();
                    let ok = items.pop().unwrap();
                    Type::Result(Box::new(ok), Box::new(err))
                }
                Type::Void => return Err(self.error("result type cannot wrap void")),
                other => Type::Result(Box::new(other), Box::new(Type::Str)),
            });
        }
        Ok(base)
    }

    fn at_enum_decl(&self) -> bool {
        matches!(self.tokens[0].kind, Kind::Name("enum"))
            && matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Name(_)))
            && matches!(self.tokens.get(2).map(|t| &t.kind), Some(Kind::Fixed("{")))
    }

    fn enum_decl(&mut self) -> Result<EnumDecl, Error> {
        let pos = self.pos();
        self.tokens.pop_front();
        let name = self.name()?;
        self.expect("{")?;
        let mut variants = Vec::new();
        while !self.eat("}") {
            if matches!(self.tokens[0].kind, Kind::End) { return Err(self.error("expected `}` to close enum")); }
            variants.push(self.name()?);
            self.eat(",");
        }
        if variants.is_empty() { return Err(Error::new(pos, "E_PARSE", "an enum needs at least one variant")); }
        Ok(EnumDecl { name, variants, pos })
    }

    // `record` is a contextual keyword: only `record Name {` at the top
    // level declares a record, so existing code may still use `record`
    // as an ordinary variable or parameter name.
    fn at_record_decl(&self) -> bool {
        matches!(self.tokens[0].kind, Kind::Name("record"))
            && matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Name(_)))
            && (matches!(self.tokens.get(2).map(|t| &t.kind), Some(Kind::Fixed("{" | "[")))
                || matches!(
                    self.tokens.get(2).map(|t| &t.kind),
                    Some(Kind::Name("extends" | "implements"))
                ))
    }

    fn type_params(&mut self) -> Result<Vec<String>, Error> {
        let mut params = Vec::new();
        if self.eat("[") {
            loop {
                params.push(self.name()?);
                if !self.eat(",") { self.expect("]")?; break; }
            }
        }
        Ok(params)
    }

    #[inline(never)]
    fn record_decl(&mut self) -> Result<(RecordDecl, Vec<Function>), Error> {
        let pos = self.pos();
        self.tokens.pop_front();
        let name = self.name()?;
        let type_params = self.type_params()?;
        let parent = if self.eat_name("extends") {
            Some(self.name()?)
        } else {
            None
        };
        let mut interfaces = Vec::new();
        if self.eat_name("implements") {
            loop {
                interfaces.push(self.name()?);
                if !self.eat(",") { break; }
            }
        }
        self.expect("{")?;
        let mut fields = Vec::new();
        let mut defaults = Vec::new();
        let mut methods = Vec::new();
        let mut functions = Vec::new();
        while !self.eat("}") {
            if matches!(self.tokens[0].kind, Kind::End) {
                return Err(self.error("expected `}` to close record"));
            }
            if self.at("fn") {
                let mut method = self.function()?;
                if method.name == "main" { return Err(Error::new(method.pos, "E_PARSE", "a method cannot be named main")); }
                methods.push(method.name.clone());
                let mut params = type_params.clone();
                params.extend(method.type_params.iter().cloned());
                method.type_params = params;
                method.name = format!("{name}.{}", method.name);
                method.args.insert(0, ("self".into(), Type::Record(name.clone())));
                method.defaults.insert(0, None);
                functions.push(method);
            } else {
                let field = self.name()?;
                self.expect(":")?;
                let ty = self.ty()?;
                let default = if self.eat("=") { Some(self.expr(0)?) } else { None };
                fields.push((field, ty));
                defaults.push(default);
            }
            self.eat(",");
        }
        if fields.is_empty() && parent.is_none() {
            return Err(Error::new(pos, "E_PARSE", "a record needs at least one field"));
        }
        Ok((RecordDecl { name, type_params, fields, defaults, methods, parent, interfaces, is_interface: false, is_trait: false, pos }, functions))
    }


    fn at_interface_decl(&self) -> bool {
        matches!(self.tokens[0].kind, Kind::Name("interface" | "trait"))
            && matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Name(_)))
            && matches!(self.tokens.get(2).map(|t| &t.kind), Some(Kind::Fixed("{")))
    }

    // `interface Speaker { fn speak() -> str }` and
    // `trait Greeter { fn greet() -> str = "..."  fn name() -> str }`.
    // A method without a body is a requirement; with a body it is a
    // default that implementing records inherit.
    fn interface_decl(&mut self) -> Result<(RecordDecl, Vec<Function>), Error> {
        let pos = self.pos();
        let is_trait = matches!(self.tokens[0].kind, Kind::Name("trait"));
        self.tokens.pop_front();
        let name = self.name()?;
        self.expect("{")?;
        let mut methods = Vec::new();
        let mut functions = Vec::new();
        while !self.eat("}") {
            if matches!(self.tokens[0].kind, Kind::End) {
                return Err(self.error("expected `}` to close interface"));
            }
            if self.eat(";") {
                continue;
            }
            let mpos = self.pos();
            self.expect("fn")?;
            let method_name = self.name()?;
            self.expect("(")?;
            let (mut args, mut defaults, variadic) = self.params()?;
            let ret = if self.eat("->") { Some(self.ty()?) } else { None };
            let body = if self.eat("=") {
                vec![Stmt {
                    kind: StmtKind::Return(Some(self.value()?)),
                    pos: mpos,
                }]
            } else if self.at("{") {
                self.block()?
            } else {
                Vec::new()
            };
            methods.push(method_name.clone());
            args.insert(0, ("self".into(), Type::Record(name.clone())));
            defaults.insert(0, None);
            functions.push(Function {
                name: format!("{name}.{method_name}"),
                type_params: Vec::new(),
                args,
                defaults,
                variadic,
                ret,
                body,
                is_async: false,
                needs: Vec::new(),
                pos: mpos,
            });
            self.eat(",");
            self.eat(";");
        }
        if methods.is_empty() {
            return Err(Error::new(pos, "E_PARSE", "an interface needs at least one method"));
        }
        Ok((
            RecordDecl {
                name,
                type_params: Vec::new(),
                fields: Vec::new(),
                defaults: Vec::new(),
                methods,
                parent: None,
                interfaces: Vec::new(),
                is_interface: true,
                is_trait,
                pos,
            },
            functions,
        ))
    }

    // Parameter list after `(`: grouped names, defaults, final rest.
    // Returns (args, defaults, variadic). Rest type T is stored as [T].
    fn params(&mut self) -> Result<(Vec<(String, Type)>, Vec<Option<Expr>>, bool), Error> {
        let mut args = Vec::new();
        let mut defaults: Vec<Option<Expr>> = Vec::new();
        let mut variadic = false;
        while !self.eat(")") {
            if variadic { return Err(self.error("rest parameter ...name must be last")); }
            let rest = self.eat("...");
            let mut names = vec![self.name()?];
            while !rest && self.at(",")
                && matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Name(_)))
                && matches!(self.tokens.get(2).map(|t| &t.kind), Some(Kind::Fixed("," | ":")))
            {
                self.tokens.pop_front();
                names.push(self.name()?);
            }
            self.expect(":")?;
            let ty = self.ty()?;
            let default = if self.eat("=") {
                if rest { return Err(self.error("rest parameter cannot have a default")); }
                Some(self.expr(0)?)
            } else { None };
            if rest {
                variadic = true;
                args.push((names.remove(0), Type::Array(Box::new(ty))));
                defaults.push(None);
            } else {
                for n in names { args.push((n, ty.clone())); defaults.push(default.clone()); }
            }
            if !self.eat(",") { self.expect(")")?; break; }
        }
        Ok((args, defaults, variadic))
    }

    // `const NAME[: type] = literal` at the top level only. The value
    // must be a literal (or another const); the checker enforces that.
    fn const_decl(&mut self) -> Result<ConstDecl, Error> {
        let pos = self.pos();
        self.expect("const")?;
        let name = self.name()?;
        let ty = if self.eat(":") {
            Some(self.ty()?)
        } else {
            None
        };
        self.expect("=")?;
        let value = self.value()?;
        Ok(ConstDecl { name, ty, value, pos })
    }

    // `extern ["lib"] fn name(arg: type, ...) [-> type]` with no body.
    fn extern_decl(&mut self) -> Result<ExternDecl, Error> {
        let pos = self.pos();
        self.expect("extern")?;
        let lib = match self.tokens.pop_front() {
            Some(Token { kind: Kind::Str(lib), .. }) => Some(lib),
            token => {
                self.tokens.push_front(token.unwrap());
                None
            }
        };
        if !self.eat("fn") {
            return Err(Error::new(
                pos,
                "E_PARSE",
                "extern needs `fn`, as in extern \"m\" fn sqrt(x: float) -> float",
            ));
        }
        let name = self.name()?;
        self.expect("(")?;
        let (args, defaults, variadic) = self.params()?;
        if defaults.iter().any(|d| d.is_some()) {
            return Err(Error::new(pos, "E_PARSE", "extern functions cannot have defaults"));
        }
        let ret = if self.eat("->") {
            self.ty()?
        } else {
            Type::Void
        };
        Ok(ExternDecl { name, lib, args, ret, variadic, pos })
    }

    #[inline(never)]
    fn function(&mut self) -> Result<Function, Error> {
        let pos = self.pos();
        let is_async = self.eat_name("async");
        self.expect("fn")?;
        let name = self.name()?;
        let type_params = self.type_params()?;
        self.expect("(")?;
        let (args, defaults, variadic) = self.params()?;
        let mut needs = Vec::new();
        if self.eat_name("needs") {
            loop {
                needs.push(self.name()?);
                if !self.eat(",") {
                    break;
                }
            }
        }
        let ret = if self.eat("->") { Some(self.ty()?) } else { None };
        let body_pos = self.pos();
        let body = if self.eat("=") {
            vec![Stmt { kind: StmtKind::Return(Some(self.value()?)), pos: body_pos }]
        } else { self.block()? };
        Ok(Function { name, type_params, args, defaults, variadic, ret, body, is_async, needs, pos })
    }

    #[inline(never)]
    fn block(&mut self) -> Result<Vec<Stmt>, Error> {
        self.expect("{")?;
        let mut body = Vec::new();
        while !self.eat("}") {
            if matches!(self.tokens[0].kind, Kind::End) {
                return Err(self.error("expected `}` to close block"));
            }
            if !self.eat(";") {
                body.push(self.nested(Self::statement)?);
            }
        }
        Ok(body)
    }

    // An assignment target is a name followed by `.field` / `[index]`
    // steps, then `=` or a compound operator. Look ahead over the whole
    // chain so `a.b == c` and `m["k"] < 1` stay expressions.
    fn assignment_op(&self) -> Option<&'a str> {
        if !matches!(self.tokens[0].kind, Kind::Name(_)) {
            return None;
        }
        let mut i = 1;
        loop {
            match self.tokens.get(i).map(|t| &t.kind) {
                Some(Kind::Fixed(".")) => {
                    if !matches!(self.tokens.get(i + 1).map(|t| &t.kind), Some(Kind::Name(_))) {
                        return None;
                    }
                    i += 2;
                }
                Some(Kind::Fixed("[")) => {
                    let mut depth = 0usize;
                    loop {
                        match self.tokens.get(i).map(|t| &t.kind) {
                            Some(Kind::Fixed("[" | "(" | "{")) => depth += 1,
                            Some(Kind::Fixed("]" | ")" | "}")) => {
                                depth -= 1;
                                i += 1;
                                if depth == 0 {
                                    break;
                                }
                                continue;
                            }
                            Some(_) => {}
                            None => return None,
                        }
                        i += 1;
                    }
                }
                _ => break,
            }
        }
        match self.tokens.get(i).map(|t| &t.kind) {
            Some(Kind::Fixed(op @ ("=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^="))) => {
                Some(op)
            }
            Some(Kind::Fixed(op @ ("<<" | ">>")))
                if matches!(self.tokens.get(i + 1).map(|t| &t.kind), Some(Kind::Fixed("="))) =>
            {
                Some(op)
            }
            _ => None,
        }
    }

    fn value(&mut self) -> Result<Expr, Error> {
        self.expr(0)
    }

    #[inline(never)]
    fn statement(&mut self) -> Result<Stmt, Error> {
        let pos = self.pos();
        let kind = if self.eat_name("provide") {
            let mut effects = vec![self.name()?];
            while self.eat(",") {
                effects.push(self.name()?);
            }
            StmtKind::Provide(effects, self.block()?)
        } else if self.eat_name("throw") {
            StmtKind::Throw(self.value()?)
        } else if matches!(self.tokens[0].kind, Kind::Name("try"))
            && matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Fixed("{")))
        {
            self.tokens.pop_front();
            let body = self.block()?;
            if !self.eat_name("catch") {
                return Err(self.error("try block needs `catch (e) { ... }`"));
            }
            self.expect("(")?;
            let name = self.name()?;
            let ty = if self.eat(":") { Some(self.ty()?) } else { None };
            self.expect(")")?;
            let catch_body = self.block()?;
            let finally_body = if self.eat_name("finally") {
                self.block()?
            } else {
                Vec::new()
            };
            StmtKind::TryCatch(body, name, ty, catch_body, finally_body)
        } else if self.eat("break") {
            StmtKind::Break
        } else if self.eat("continue") {
            StmtKind::Continue
        } else if self.eat("let") {
            if self.at("[") || self.at("(") || self.at("{") {
                let record = self.at("{");
                let close = if self.at("[") { "]" } else if record { "}" } else { ")" };
                self.tokens.pop_front();
                let mut names = Vec::new();
                while !self.eat(close) {
                    names.push(self.name()?);
                    if !self.eat(",") { self.expect(close)?; break; }
                }
                if names.is_empty() { return Err(self.error("destructuring needs at least one name")); }
                self.expect("=")?;
                StmtKind::LetPattern(names, record, self.value()?)
            } else {
                let name = self.name()?;
                let annotation = if self.eat(":") { Some(self.ty()?) } else { None };
                self.expect("=")?;
                StmtKind::Let(name, annotation, self.value()?)
            }
        } else if self.eat("if") {
            if self.eat("let") || matches!(self.tokens[0].kind, Kind::Name("ok"))
                && matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Name(_)))
                && matches!(self.tokens.get(2).map(|t| &t.kind), Some(Kind::Fixed("=")))
            {
                let is_ok = matches!(self.tokens[0].kind, Kind::Name("ok"));
                if is_ok { self.tokens.pop_front(); }
                let name = self.name()?;
                self.expect("=")?;
                let source = self.value()?;
                let then = self.block()?;
                let otherwise = if self.eat("else") { self.block()? } else { Vec::new() };
                StmtKind::IfLet(name, source, then, otherwise, is_ok)
            } else {
                let condition = self.value()?;
                let then = self.block()?;
                let otherwise = if !self.eat("else") {
                    Vec::new()
                } else if self.at("if") {
                    vec![self.nested(Self::statement)?]
                } else { self.block()? };
                StmtKind::If(condition, then, otherwise)
            }
        } else if self.eat("match") {
            let subject = self.value()?;
            self.expect("{")?;
            let mut cases = Vec::new();
            let mut otherwise = Vec::new();
            while !self.eat("}") {
                if matches!(self.tokens[0].kind, Kind::End) { return Err(self.error("expected `}` to close match")); }
                if self.eat("else") {
                    otherwise = self.block()?;
                } else {
                    self.expect("case")?;
                    let pattern = self.value()?;
                    cases.push((pattern, self.block()?));
                }
                self.eat(",");
            }
            if cases.is_empty() { return Err(Error::new(pos, "E_PARSE", "match needs at least one case")); }
            StmtKind::Match(subject, cases, otherwise)
        } else if self.eat("while") {
            StmtKind::While(self.value()?, self.block()?)
        } else if self.eat("for") {
            let first = self.name()?;
            if self.eat(",") {
                let second = self.name()?;
                self.expect("in")?;
                StmtKind::ForPair(first, second, self.value()?, self.block()?)
            } else {
                self.expect("in")?;
                StmtKind::For(first, self.value()?, self.block()?)
            }
        } else if self.eat("return") {
            let bare = matches!(self.tokens[0].kind, Kind::End | Kind::Fixed(";" | "}"))
                || self.source[pos + "return".len()..self.pos()].contains('\n');
            StmtKind::Return(if bare { None } else { Some(self.value()?) })
        } else if let Some(op) = self.assignment_op() {
            let target = self.lvalue()?;
            self.expect(op)?;
            if matches!(op, "<<" | ">>") { self.expect("=")?; }
            let value = self.value()?;
            let compound = (op != "=").then(|| op.trim_end_matches('=').to_string());
            StmtKind::Assign(target, compound, value)
        } else {
            StmtKind::Expr(self.value()?)
        };
        Ok(Stmt { kind, pos })
    }

    // Assignment targets only: a name plus `.field` / `[index]` steps.
    // Parsing a full expression here would swallow `<<` in `x <<= 1`
    // as a shift operator.
    fn lvalue(&mut self) -> Result<Expr, Error> {
        let pos = self.pos();
        let name = self.name()?;
        let mut target = Expr {
            kind: ExprKind::Var(name),
            pos,
        };
        loop {
            if self.at("[") {
                let pos = self.pos();
                self.expect("[")?;
                let index = self.nested(|p| p.expr(0))?;
                self.expect("]")?;
                target = Expr {
                    kind: ExprKind::Index(Box::new(target), Box::new(index)),
                    pos,
                };
            } else if self.at(".") {
                let pos = self.pos();
                self.expect(".")?;
                let field = self.name()?;
                target = Expr {
                    kind: ExprKind::Field(Box::new(target), field),
                    pos,
                };
            } else {
                return Ok(target);
            }
        }
    }

    #[inline(never)]
    fn list(&mut self, call: Option<&str>) -> Result<ExprKind, Error> {
        let end = if call.is_some() { ")" } else { "]" };
        let mut items = Vec::new();
        while !self.eat(end) {
            let spread_pos = self.pos();
            let spread = self.eat("...");
            let item = self.expr(0)?;
            let item = if spread { Expr { kind: ExprKind::Spread(Box::new(item)), pos: spread_pos } } else { item };
            if self.at("for") {
                match call {
                    None if items.is_empty() && !matches!(item.kind, ExprKind::Spread(_)) => {
                        self.expect("for")?;
                        let variable = self.name()?;
                        self.expect("in")?;
                        let source = self.expr(0)?;
                        let predicate = if self.eat("if") { Some(Box::new(self.expr(0)?)) } else { None };
                        self.expect("]")?;
                        return Ok(ExprKind::Comprehension(Box::new(item), variable, Box::new(source), predicate));
                    }
                    Some(name @ ("sum" | "min" | "max")) if items.is_empty() => {
                        return self.reduction(name, item);
                    }
                    _ => {
                        return Err(
                            self.error("a generator must be the only argument of sum, min or max")
                        )
                    }
                }
            }
            items.push(item);
            if !self.eat(",") {
                self.expect(end)?;
                break;
            }
        }
        Ok(match call {
            Some(name) => ExprKind::Call(name.into(), items),
            None => ExprKind::Array(items),
        })
    }

    fn reduction(&mut self, name: &str, projection: Expr) -> Result<ExprKind, Error> {
        self.expect("for")?;
        let variable = self.name()?;
        self.expect("in")?;
        let source = self.expr(0)?;
        let predicate = if self.eat("if") {
            Some(Box::new(self.expr(0)?))
        } else {
            None
        };
        self.expect(")")?;
        Ok(ExprKind::Reduce(
            name.into(),
            Box::new(projection),
            variable,
            Box::new(source),
            predicate,
        ))
    }

    // Every node owns a distinct token offset: types are keyed by Expr.pos.
    fn call_args(&mut self) -> Result<Vec<Expr>, Error> {
        // Current token is just after `(`.
        match self.list(Some(""))? {
            ExprKind::Call(_, args) => Ok(args),
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn expr(&mut self, min_prec: u8) -> Result<Expr, Error> {
        self.expr_coalesce(min_prec, true)
    }

    // `allow_coalesce` is false only for one operand of a `??`
    // chain being collected iteratively below: the operand may
    // still hold pipes, a ternary, and nested `??` inside
    // brackets or ternary branches, but a top-level `??` ends
    // the operand and continues the chain instead of recursing.
    #[inline(never)]
    fn expr_coalesce(&mut self, min_prec: u8, allow_coalesce: bool) -> Result<Expr, Error> {
        let mut left = self.nested(Self::prefix)?;
        loop {
            if self.at("[") {
                let pos = self.pos();
                self.expect("[")?;
                if self.eat(":") {
                    let end = if self.at("]") { None } else { Some(Box::new(self.nested(|p| p.expr(0))?)) };
                    self.expect("]")?;
                    left = Expr { kind: ExprKind::Slice(Box::new(left), None, end), pos };
                } else {
                    let first = self.nested(|p| p.expr(0))?;
                    if self.eat(":") {
                        let end = if self.at("]") { None } else { Some(Box::new(self.nested(|p| p.expr(0))?)) };
                        self.expect("]")?;
                        left = Expr { kind: ExprKind::Slice(Box::new(left), Some(Box::new(first)), end), pos };
                    } else {
                        self.expect("]")?;
                        left = Expr { kind: ExprKind::Index(Box::new(left), Box::new(first)), pos };
                    }
                }
            } else if self.at(".") || self.at("?.") {
                let pos = self.pos();
                let optional = self.eat("?.");
                if !optional { self.expect(".")?; }
                let field = self.name()?;
                if self.eat("(") {
                    let args = self.call_args()?;
                    left = Expr { kind: ExprKind::MethodCall(Box::new(left), field, args, optional), pos };
                } else if optional {
                    left = Expr { kind: ExprKind::OptField(Box::new(left), field), pos };
                } else {
                    left = Expr { kind: ExprKind::Field(Box::new(left), field), pos };
                }
            } else if self.at("(") {
                // Calling a function value: cb(x), handlers[i](x), (fn..)(x)
                let pos = self.pos();
                self.expect("(")?;
                let args = self.call_args()?;
                left = Expr { kind: ExprKind::CallExpr(Box::new(left), args), pos };
            } else {
                break;
            }
        }
        loop {
            // Pipe: x |> f(a) == f(x, a); x |> obj.m(a) == obj.m(x, a); x |> f == f(x)
            if min_prec == 0 && self.at("|>") {
                let pos = self.pos();
                self.tokens.pop_front();
                let target_pos = self.pos();
                let name = self.name()?;
                if self.at(".") {
                    self.expect(".")?;
                    let method = self.name()?;
                    let mut args = vec![left];
                    if self.eat("(") { args.extend(self.call_args()?); }
                    left = Expr { kind: ExprKind::MethodCall(Box::new(Expr { kind: ExprKind::Var(name), pos: target_pos }), method, args, false), pos };
                } else {
                    let mut args = vec![left];
                    if self.eat("(") { args.extend(self.call_args()?); }
                    left = Expr { kind: ExprKind::Call(name, args), pos };
                }
                continue;
            }
            if min_prec == 0 && allow_coalesce && self.at("??") {
                // `a ?? b ?? c ...` is right-associative, so a
                // recursive parse would nest once per operand.
                // Collect the operands iteratively (each one
                // still counts one depth level, as the recursive
                // right side did) and fold them right-deep.
                let mut operands = vec![left];
                let mut positions = Vec::new();
                while self.at("??") {
                    positions.push(self.pos());
                    self.tokens.pop_front();
                    let operand = self.nested(|p| p.expr_coalesce(0, false))?;
                    operands.push(operand);
                }
                let mut folded = operands.pop().expect("coalesce operand");
                while let Some(operand) = operands.pop() {
                    let pos = positions.pop().expect("coalesce position");
                    folded = Expr {
                        kind: ExprKind::Binary(
                            "??".into(),
                            Box::new(operand),
                            Box::new(folded),
                        ),
                        pos,
                    };
                }
                left = folded;
                continue;
            }
            if self.at("in") {
                let prec = 7;
                if prec < min_prec { break; }
                let pos = self.pos();
                self.tokens.pop_front();
                let right = self.nested(|p| p.expr(prec + 1))?;
                left = Expr { kind: ExprKind::Binary("in".into(), Box::new(left), Box::new(right)), pos };
                continue;
            }
            let Kind::Fixed(op) = self.tokens[0].kind else { break };
            let prec = match op {
                "||" => 1,
                "&&" => 2,
                "|" => 3,
                "^" => 4,
                "&" => 5,
                "==" | "!=" => 6,
                "<" | ">" | "<=" | ">=" => 7,
                "<<" | ">>" => 8,
                "+" | "-" => 9,
                "*" | "/" | "%" => 10,
                _ => break,
            };
            if prec < min_prec { break; }
            let pos = self.pos();
            self.tokens.pop_front();
            let right = self.nested(|p| p.expr(prec + 1))?;
            left = Expr { kind: ExprKind::Binary(op.into(), Box::new(left), Box::new(right)), pos };
        }
        let pos = self.pos();
        if min_prec == 0 && self.at("?") && !self.at("??") && !self.at("?.") {
            self.tokens.pop_front();
            let yes = self.nested(|p| p.expr(0))?;
            self.expect(":")?;
            let no = self.nested(|p| p.expr(0))?;
            left = Expr { kind: ExprKind::Choose(Box::new(left), Box::new(yes), Box::new(no)), pos };
        }
        Ok(left)
    }

    #[inline(never)]
    fn record_literal(&mut self, name: &str) -> Result<ExprKind, Error> {
        self.expect("{")?;
        let mut fields = Vec::new();
        while !self.eat("}") {
            let field = self.name()?;
            self.expect(":")?;
            fields.push((field, self.expr(0)?));
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Ok(ExprKind::Record(name.into(), fields))
    }

    #[inline(never)]
    fn map_literal(&mut self) -> Result<ExprKind, Error> {
        let mut entries = Vec::new();
        while !self.eat("}") {
            let key = self.expr(0)?;
            self.expect(":")?;
            let value = self.expr(0)?;
            entries.push((key, value));
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Ok(ExprKind::Map(entries))
    }

    #[inline(never)]
    fn template(&mut self, value: &str, pos: usize) -> Result<ExprKind, Error> {
        let mut parts: Vec<Expr> = Vec::new();
        let bytes = value.as_bytes();
        let mut i = 0usize;
        let mut text_start = 0usize;
        while i < bytes.len() {
            if value[i..].starts_with("$${") {
                let mut text = value[text_start..i].to_string();
                text.push_str("${");
                parts.push(Expr { kind: ExprKind::Str(text), pos: pos + 1 + text_start });
                i += 3;
                text_start = i;
                continue;
            }
            if value[i..].starts_with("${") {
                if text_start < i {
                    parts.push(Expr { kind: ExprKind::Str(value[text_start..i].into()), pos: pos + 1 + text_start });
                }
                let frag_start = i + 2;
                let mut depth = 1usize;
                let mut j = frag_start;
                let mut in_str = false;
                while j < bytes.len() {
                    match bytes[j] {
                        b'"' => in_str = !in_str,
                        b'{' if !in_str => depth += 1,
                        b'}' if !in_str => {
                            depth -= 1;
                            if depth == 0 { break; }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if depth != 0 {
                    return Err(Error::new(pos + 1 + i, "E_PARSE", "unterminated ${...} in string"));
                }
                let fragment = &value[frag_start..j];
                let mut sub = Parser {
                    source: fragment,
                    lambdas: Vec::new(),
                    lambda_count: self.lambda_count,
                    tokens: lex(fragment)?,
                    depth: 0,
                };
                let mut expr = sub.expr(0)?;
                if !matches!(sub.tokens[0].kind, Kind::End) {
                    return Err(Error::new(pos + 1 + frag_start, "E_PARSE", "bad expression in ${...}"));
                }
                self.lambda_count = sub.lambda_count;
                shift_expr_pos(&mut expr, pos + 1 + frag_start);
                for mut lambda in sub.lambdas {
                    shift_function_pos(&mut lambda, pos + 1 + frag_start);
                    self.lambdas.push(lambda);
                }
                parts.push(expr);
                i = j + 1;
                text_start = i;
                continue;
            }
            i += value[i..].chars().next().unwrap().len_utf8();
        }
        if text_start < value.len() {
            parts.push(Expr { kind: ExprKind::Str(value[text_start..].into()), pos: pos + 1 + text_start });
        }
        Ok(ExprKind::Template(parts))
    }

    #[inline(never)]
    fn prefix(&mut self) -> Result<Expr, Error> {
        let Token { kind, pos } = self.tokens.pop_front().unwrap();
        let kind = match kind {
            Kind::Number(text) => {
                let radix = text.starts_with("0x")
                    || text.starts_with("0X")
                    || text.starts_with("0o")
                    || text.starts_with("0O");
                if !radix && (text.contains('.') || text.contains(['e', 'E'])) {
                    let value: f64 = text.replace('_', "").parse().map_err(|_| {
                        Error::new(pos, "E_PARSE", "invalid float literal")
                    })?;
                    if !value.is_finite() {
                        return Err(Error::new(pos, "E_PARSE", "float literal out of range"));
                    }
                    ExprKind::Float(value)
                } else {
                    ExprKind::Int(
                        match text
                            .strip_prefix("0x")
                            .or_else(|| text.strip_prefix("0X"))
                            .map(|digits| (digits, 16))
                            .or_else(|| {
                                text.strip_prefix("0o")
                                    .or_else(|| text.strip_prefix("0O"))
                                    .map(|digits| (digits, 8))
                            }) {
                            Some((digits, radix)) => {
                                i64::from_str_radix(&digits.replace('_', ""), radix)
                            }
                            None => text.replace('_', "").parse(),
                        }
                        .map_err(|_| {
                            Error::new(pos, "E_PARSE", "integer exceeds signed 64-bit range")
                        })?,
                    )
                }
            }
            Kind::Str(value) => {
                if value.contains("${") { self.template(&value, pos)? } else { ExprKind::Str(value) }
            }
            Kind::Fixed("fn") => {
                self.expect("(")?;
                let (args, defaults, variadic) = self.params()?;
                let ret = if self.eat("->") { Some(self.ty()?) } else { None };
                let body_pos = self.pos();
                let body = if self.eat("=") {
                    vec![Stmt { kind: StmtKind::Return(Some(self.value()?)), pos: body_pos }]
                } else { self.block()? };
                self.lambda_count += 1;
                let name = format!("__lambda_{}_{}", pos, self.lambda_count);
                self.lambdas.push(Function { name: name.clone(), type_params: Vec::new(), args, defaults, variadic, ret, body, is_async: false, needs: Vec::new(), pos });
                ExprKind::Var(name)
            }
            Kind::Name("try") if matches!(self.tokens[0].kind, Kind::Name(_) | Kind::Fixed("(" | "[" | "{")) => {
                ExprKind::Try(Box::new(self.expr(11)?))
            }
            Kind::Name("await") => ExprKind::Await(Box::new(self.expr(11)?)),
            Kind::Name("move") => ExprKind::Move(Box::new(self.expr(11)?)),
            Kind::Name("borrow") => ExprKind::Borrow(Box::new(self.expr(11)?)),
            Kind::Fixed("true") => ExprKind::Bool(true),
            Kind::Fixed("false") => ExprKind::Bool(false),
            Kind::Name(name) if self.eat("(") => self.list(Some(name))?,
            Kind::Name(name) if matches!(self.tokens[0].kind, Kind::Fixed("[")) => {
                // `identity[int](5)` or `Box[int]{value: 5}`: type
                // arguments, not indexing. Speculative: if the bracket
                // content is not a type list followed by `(` or `{`,
                // restore and treat it as a plain variable (indexing
                // is handled by the postfix loop).
                let saved = self.tokens.clone();
                let attempt = (|| -> Result<Option<ExprKind>, Error> {
                    self.expect("[")?;
                    let mut args = Vec::new();
                    loop {
                        args.push(dump_type(&self.ty()?));
                        if !self.eat(",") { self.expect("]")?; break; }
                    }
                    let mangled = format!("{name}[{}]", args.join(","));
                    if self.eat("(") {
                        Ok(Some(self.list(Some(&mangled))?))
                    } else if matches!(self.tokens[0].kind, Kind::Fixed("{"))
                        && ((matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Name(_)))
                            && matches!(self.tokens.get(2).map(|t| &t.kind), Some(Kind::Fixed(":"))))
                            || matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Fixed("}"))))
                    {
                        Ok(Some(self.record_literal(&mangled)?))
                    } else {
                        Ok(None)
                    }
                })();
                match attempt {
                    Ok(Some(kind)) => kind,
                    _ => {
                        self.tokens = saved;
                        ExprKind::Var(name.into())
                    }
                }
            }
            // `Name{field: ...}` is a record literal. Requiring `field:`
            // after `{` keeps `if ok { ... }` a block, never a literal.
            // `Name{}` with an uppercase name is an (incomplete) record
            // literal, so the checker can name the missing fields instead
            // of parsing a variable followed by an empty map.
            Kind::Name(name)
                if matches!(self.tokens[0].kind, Kind::Fixed("{"))
                    && ((matches!(self.tokens.get(1).map(|t| &t.kind), Some(Kind::Name(_)))
                        && matches!(
                            self.tokens.get(2).map(|t| &t.kind),
                            Some(Kind::Fixed(":"))
                        ))
                        || (name.starts_with(|c: char| c.is_ascii_uppercase())
                            && matches!(
                                self.tokens.get(1).map(|t| &t.kind),
                                Some(Kind::Fixed("}"))
                            ))) =>
            {
                self.record_literal(name)?
            }
            Kind::Name(name) => ExprKind::Var(name.into()),
            Kind::Fixed("[") => self.list(None)?,
            Kind::Fixed("{") => self.map_literal()?,
            Kind::Fixed("(") => {
                let first = self.expr(0)?;
                if self.eat(",") {
                    let mut items = vec![first];
                    while !self.eat(")") {
                        items.push(self.expr(0)?);
                        if !self.eat(",") { self.expect(")")?; break; }
                    }
                    ExprKind::Tuple(items)
                } else {
                    self.expect(")")?;
                    return Ok(first);
                }
            }
            // The magnitude of i64::MIN cannot itself be represented as an i64.
            Kind::Fixed("-")
                if matches!(self.tokens[0].kind, Kind::Number("9223372036854775808")) =>
            {
                self.tokens.pop_front();
                ExprKind::Int(i64::MIN)
            }
            Kind::Fixed(op @ ("!" | "-" | "~")) => {
                ExprKind::Unary(op.into(), Box::new(self.expr(11)?))
            }
            _ => return Err(Error::new(pos, "E_PARSE", "expected an expression")),
        };
        Ok(Expr { kind, pos })
    }
}

// ---- AST dump (`gw ast`) ----
// Stable indented text form of one parsed file. The self-hosting parser
// in selfhost/parser.gw prints exactly this format, and selfhost/check.sh
// diffs the two on the fixture and every example. Imports are listed,
// not followed; the checker does not run.

fn dump_type(ty: &Type) -> String {
    match ty {
        Type::Int => "int".into(),
        Type::Float => "float".into(),
        Type::Bool => "bool".into(),
        Type::Str => "str".into(),
        Type::Bytes => "bytes".into(),
        Type::Array(item) => format!("[{}]", dump_type(item)),
        Type::Record(name) | Type::Enum(name) => name.clone(),
        Type::Map(value) => format!("{{str:{}}}", dump_type(value)),
        Type::Optional(inner) => format!("{}?", dump_type(inner)),
        Type::Tuple(items) => format!(
            "({})",
            items.iter().map(dump_type).collect::<Vec<_>>().join(", ")
        ),
        Type::Func(params, ret) => format!(
            "fn({}) -> {}",
            params.iter().map(dump_type).collect::<Vec<_>>().join(", "),
            dump_type(ret)
        ),
        Type::Result(ok, err) => {
            if **err == Type::Str {
                format!("{}!", dump_type(ok))
            } else {
                format!("({}, {})!", dump_type(ok), dump_type(err))
            }
        }
        Type::Ptr(inner) => {
            if **inner == Type::Void {
                "ptr".into()
            } else {
                format!("ptr[{}]", dump_type(inner))
            }
        }
        Type::Void => "void".into(),
    }
}

/// Match the runtime's float printing (C `%.15g`, plus `.0` so a float
/// never looks like an int) so the .gw parser, which formats through
/// `str(float)`, prints the same digits.
fn dump_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf".into() } else { "inf".into() };
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    // %.15g: 15 significant digits; scientific when the decimal exponent
    // is < -4 or >= 15, fixed otherwise, trailing zeros removed.
    let sci = format!("{:.14e}", value); // d.dddddddddddddd e<exp>
    let (mantissa, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let mut out = String::from(sign);
    if !(-4..15).contains(&exp) {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&format!("e{}{:02}", if exp < 0 { "-" } else { "+" }, exp.abs()));
    } else if exp >= 0 {
        let int_len = (exp + 1) as usize;
        if digits.len() <= int_len {
            out.push_str(digits);
            out.push_str(&"0".repeat(int_len - digits.len()));
        } else {
            out.push_str(&digits[..int_len]);
            out.push('.');
            out.push_str(&digits[int_len..]);
        }
    } else {
        out.push_str("0.");
        out.push_str(&"0".repeat((-exp - 1) as usize));
        out.push_str(digits);
    }
    if !out.contains(['.', 'e']) {
        out.push_str(".0");
    }
    out
}

fn dump_str(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn dump_line(out: &mut String, depth: usize, text: &str) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(text);
    out.push('\n');
}

fn dump_expr(out: &mut String, depth: usize, expr: &Expr) {
    // Explicit stack: a flat chain dumps one indent level per
    // link, so the output itself is quadratic in chain length
    // (that is the format), but the walk must not recurse.
    enum Dump<'a> {
        Expr(usize, &'a Expr),
        Line(usize, String),
    }
    let mut stack = vec![Dump::Expr(depth, expr)];
    while let Some(item) = stack.pop() {
        let (depth, expr) = match item {
            Dump::Line(depth, text) => {
                dump_line(out, depth, &text);
                continue;
            }
            Dump::Expr(depth, expr) => (depth, expr),
        };
        let mut children: Vec<Dump> = Vec::new();
        let header = match &expr.kind {
            ExprKind::Int(v) => format!("int {v}"),
            ExprKind::Float(v) => format!("float {}", dump_float(*v)),
            ExprKind::Bool(v) => format!("bool {v}"),
            ExprKind::Str(v) => format!("str {}", dump_str(v)),
            ExprKind::Var(name) => format!("var {name}"),
            ExprKind::NoneLit => "none".into(),
            ExprKind::Array(items) => {
                children.extend(items.iter().map(|i| Dump::Expr(depth + 1, i)));
                "array".into()
            }
            ExprKind::Tuple(items) => {
                children.extend(items.iter().map(|i| Dump::Expr(depth + 1, i)));
                "tuple".into()
            }
            ExprKind::Template(parts) => {
                children.extend(parts.iter().map(|i| Dump::Expr(depth + 1, i)));
                "template".into()
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    children.push(Dump::Line(depth + 1, "entry".into()));
                    children.push(Dump::Expr(depth + 2, key));
                    children.push(Dump::Expr(depth + 2, value));
                }
                "map".into()
            }
            ExprKind::Record(name, fields) => {
                for (field, value) in fields {
                    children.push(Dump::Line(depth + 1, format!("field {field}")));
                    children.push(Dump::Expr(depth + 2, value));
                }
                format!("record-lit {name}")
            }
            ExprKind::Index(base, index) => {
                children.push(Dump::Expr(depth + 1, base));
                children.push(Dump::Expr(depth + 1, index));
                "index".into()
            }
            ExprKind::Slice(base, start, end) => {
                children.push(Dump::Expr(depth + 1, base));
                for bound in [start, end] {
                    match bound {
                        Some(bound) => children.push(Dump::Expr(depth + 1, bound)),
                        None => children.push(Dump::Line(depth + 1, "missing".into())),
                    }
                }
                "slice".into()
            }
            ExprKind::Field(base, field) => {
                children.push(Dump::Expr(depth + 1, base));
                format!("field {field}")
            }
            ExprKind::OptField(base, field) => {
                children.push(Dump::Expr(depth + 1, base));
                format!("opt-field {field}")
            }
            ExprKind::Unary(op, inner) => {
                children.push(Dump::Expr(depth + 1, inner));
                format!("unary {op}")
            }
            ExprKind::Binary(op, left, right) => {
                children.push(Dump::Expr(depth + 1, left));
                children.push(Dump::Expr(depth + 1, right));
                format!("binary {op}")
            }
            ExprKind::Choose(cond, yes, no) => {
                children.push(Dump::Expr(depth + 1, cond));
                children.push(Dump::Expr(depth + 1, yes));
                children.push(Dump::Expr(depth + 1, no));
                "choose".into()
            }
            ExprKind::Call(name, args) => {
                children.extend(args.iter().map(|a| Dump::Expr(depth + 1, a)));
                format!("call {name}")
            }
            ExprKind::CallExpr(callee, args) => {
                children.push(Dump::Expr(depth + 1, callee));
                children.extend(args.iter().map(|a| Dump::Expr(depth + 1, a)));
                "call-expr".into()
            }
            ExprKind::MethodCall(base, method, args, optional) => {
                children.push(Dump::Expr(depth + 1, base));
                children.extend(args.iter().map(|a| Dump::Expr(depth + 1, a)));
                format!("method {method}{}", if *optional { " optional" } else { "" })
            }
            ExprKind::Spread(inner) => {
                children.push(Dump::Expr(depth + 1, inner));
                "spread".into()
            }
            ExprKind::Move(inner) => {
                children.push(Dump::Expr(depth + 1, inner));
                "move".into()
            }
            ExprKind::Borrow(inner) => {
                children.push(Dump::Expr(depth + 1, inner));
                "borrow".into()
            }
            ExprKind::Await(inner) => {
                children.push(Dump::Expr(depth + 1, inner));
                "await".into()
            }
            ExprKind::Try(inner) => {
                children.push(Dump::Expr(depth + 1, inner));
                "try".into()
            }
            ExprKind::Comprehension(proj, var, source, pred) => {
                children.push(Dump::Expr(depth + 1, proj));
                children.push(Dump::Expr(depth + 1, source));
                match pred {
                    Some(pred) => children.push(Dump::Expr(depth + 1, pred)),
                    None => children.push(Dump::Line(depth + 1, "missing".into())),
                }
                format!("comprehension {var}")
            }
            ExprKind::Reduce(name, proj, var, source, pred) => {
                children.push(Dump::Expr(depth + 1, proj));
                children.push(Dump::Expr(depth + 1, source));
                match pred {
                    Some(pred) => children.push(Dump::Expr(depth + 1, pred)),
                    None => children.push(Dump::Line(depth + 1, "missing".into())),
                }
                format!("reduce {name} {var}")
            }
        };
        dump_line(out, depth, &header);
        stack.extend(children.into_iter().rev());
    }
}

fn dump_block(out: &mut String, depth: usize, body: &[Stmt]) {
    for stmt in body {
        dump_stmt(out, depth, stmt);
    }
}

fn dump_stmt(out: &mut String, depth: usize, stmt: &Stmt) {
    let line = |out: &mut String, text: String| dump_line(out, depth, &text);
    match &stmt.kind {
        StmtKind::Let(name, ty, value) => {
            line(
                out,
                match ty {
                    Some(ty) => format!("let {name} {}", dump_type(ty)),
                    None => format!("let {name}"),
                },
            );
            dump_expr(out, depth + 1, value);
        }
        StmtKind::LetPattern(names, record, value) => {
            line(
                out,
                format!(
                    "let-pattern {} {}",
                    if *record { "record" } else { "seq" },
                    names.join(" ")
                ),
            );
            dump_expr(out, depth + 1, value);
        }
        StmtKind::Assign(target, compound, value) => {
            line(
                out,
                match compound {
                    Some(op) => format!("assign {op}"),
                    None => "assign".into(),
                },
            );
            dump_expr(out, depth + 1, target);
            dump_expr(out, depth + 1, value);
        }
        StmtKind::If(cond, then, otherwise) => {
            line(out, "if".into());
            dump_expr(out, depth + 1, cond);
            dump_line(out, depth + 1, "then");
            dump_block(out, depth + 2, then);
            dump_line(out, depth + 1, "else");
            dump_block(out, depth + 2, otherwise);
        }
        StmtKind::IfLet(name, source, then, otherwise, is_ok) => {
            line(
                out,
                format!("{} {name}", if *is_ok { "if-ok" } else { "if-let" }),
            );
            dump_expr(out, depth + 1, source);
            dump_line(out, depth + 1, "then");
            dump_block(out, depth + 2, then);
            dump_line(out, depth + 1, "else");
            dump_block(out, depth + 2, otherwise);
        }
        StmtKind::While(cond, body) => {
            line(out, "while".into());
            dump_expr(out, depth + 1, cond);
            dump_line(out, depth + 1, "body");
            dump_block(out, depth + 2, body);
        }
        StmtKind::For(name, source, body) => {
            line(out, format!("for {name}"));
            dump_expr(out, depth + 1, source);
            dump_line(out, depth + 1, "body");
            dump_block(out, depth + 2, body);
        }
        StmtKind::ForPair(first, second, source, body) => {
            line(out, format!("for-pair {first} {second}"));
            dump_expr(out, depth + 1, source);
            dump_line(out, depth + 1, "body");
            dump_block(out, depth + 2, body);
        }
        StmtKind::Match(subject, cases, otherwise) => {
            line(out, "match".into());
            dump_expr(out, depth + 1, subject);
            for (pattern, body) in cases {
                dump_line(out, depth + 1, "case");
                dump_expr(out, depth + 2, pattern);
                dump_block(out, depth + 2, body);
            }
            dump_line(out, depth + 1, "else");
            dump_block(out, depth + 2, otherwise);
        }
        StmtKind::Provide(effects, body) => {
            line(out, format!("provide {}", effects.join(",")));
            dump_block(out, depth + 1, body);
        }
        StmtKind::Throw(value) => {
            line(out, "throw".into());
            dump_expr(out, depth + 1, value);
        }
        StmtKind::TryCatch(body, name, ty, catch_body, finally_body) => {
            line(out, "try".into());
            dump_block(out, depth + 1, body);
            dump_line(
                out,
                depth + 1,
                &match ty {
                    Some(ty) => format!("catch {name} {}", dump_type(ty)),
                    None => format!("catch {name}"),
                },
            );
            dump_block(out, depth + 2, catch_body);
            if !finally_body.is_empty() {
                dump_line(out, depth + 1, "finally");
                dump_block(out, depth + 2, finally_body);
            }
        }
        StmtKind::Return(value) => {
            line(out, "return".into());
            if let Some(value) = value {
                dump_expr(out, depth + 1, value);
            }
        }
        StmtKind::Break => line(out, "break".into()),
        StmtKind::Continue => line(out, "continue".into()),
        StmtKind::Expr(expr) => {
            line(out, "expr".into());
            dump_expr(out, depth + 1, expr);
        }
    }
}

fn dump_function(out: &mut String, depth: usize, function: &Function) {
    dump_line(out, depth, &format!("{}fn {}{}", if function.is_async { "async " } else { "" }, function.name,
        if function.type_params.is_empty() { String::new() }
        else { format!("[{}]", function.type_params.join(",")) }));
    if !function.needs.is_empty() {
        dump_line(out, depth + 1, &format!("needs {}", function.needs.join(",")));
    }
    for (i, (name, ty)) in function.args.iter().enumerate() {
        let rest = function.variadic && i + 1 == function.args.len();
        dump_line(
            out,
            depth + 1,
            &format!(
                "param {}{} {}",
                if rest { "..." } else { "" },
                name,
                dump_type(ty)
            ),
        );
        if let Some(default) = &function.defaults[i] {
            dump_line(out, depth + 2, "default");
            dump_expr(out, depth + 3, default);
        }
    }
    if let Some(ret) = &function.ret {
        dump_line(out, depth + 1, &format!("returns {}", dump_type(ret)));
    }
    dump_line(out, depth + 1, "body");
    dump_block(out, depth + 2, &function.body);
}

pub fn dump_module(module: &Module) -> String {
    let mut out = String::from("module\n");
    for import in &module.imports {
        dump_line(&mut out, 1, &format!("import {}", dump_str(&import.path)));
    }
    for decl in &module.records {
        let kind = if decl.is_trait {
            "trait"
        } else if decl.is_interface {
            "interface"
        } else {
            "record"
        };
        let mut head = format!("{kind} {}{}", decl.name,
            if decl.type_params.is_empty() { String::new() }
            else { format!("[{}]", decl.type_params.join(",")) });
        if let Some(parent) = &decl.parent {
            head += &format!(" extends {parent}");
        }
        if !decl.interfaces.is_empty() {
            head += &format!(" implements {}", decl.interfaces.join(","));
        }
        dump_line(&mut out, 1, &head);
        for (i, (field, ty)) in decl.fields.iter().enumerate() {
            dump_line(&mut out, 2, &format!("field {field} {}", dump_type(ty)));
            if let Some(default) = &decl.defaults[i] {
                dump_line(&mut out, 3, "default");
                dump_expr(&mut out, 4, default);
            }
        }
        for method in &decl.methods {
            dump_line(&mut out, 2, &format!("method {method}"));
        }
    }
    for decl in &module.enums {
        dump_line(
            &mut out,
            1,
            &format!("enum {} {}", decl.name, decl.variants.join(" ")),
        );
    }
    for decl in &module.consts {
        dump_line(
            &mut out,
            1,
            &match &decl.ty {
                Some(ty) => format!("const {} {}", decl.name, dump_type(ty)),
                None => format!("const {}", decl.name),
            },
        );
        dump_expr(&mut out, 2, &decl.value);
    }
    for decl in &module.externs {
        dump_line(
            &mut out,
            1,
            &match &decl.lib {
                Some(lib) => format!("extern {} {}", dump_str(lib), decl.name),
                None => format!("extern {}", decl.name),
            },
        );
        for (index, (name, ty)) in decl.args.iter().enumerate() {
            let rest = decl.variadic && index + 1 == decl.args.len();
            dump_line(
                &mut out,
                2,
                &format!(
                    "param {}{name} {}",
                    if rest { "..." } else { "" },
                    dump_type(ty)
                ),
            );
        }
        dump_line(&mut out, 2, &format!("returns {}", dump_type(&decl.ret)));
    }
    // Top-level statements live in a synthetic main; an empty file gets
    // one too. Print them as `toplevel`, never as a written function.
    for function in &module.functions {
        if module.synthetic_main && function.name == "main" && !function.name.starts_with("__lambda") {
            dump_line(&mut out, 1, "toplevel");
            dump_block(&mut out, 2, &function.body);
        } else {
            dump_function(&mut out, 1, function);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_parameters_and_expression_body() {
        let functions =
            parse("fn add(a, b: int, xs: [bool], tag: str) -> int = a + b;\nfn id(x: int) = x")
                .unwrap();
        let add = &functions[0];
        assert_eq!(add.name, "add");
        assert_eq!(
            add.args,
            [
                ("a".into(), Type::Int),
                ("b".into(), Type::Int),
                ("xs".into(), Type::Array(Box::new(Type::Bool))),
                ("tag".into(), Type::Str),
            ]
        );
        assert_eq!(add.ret, Some(Type::Int));
        assert!(matches!(add.body[0].kind, StmtKind::Return(Some(_))));
        assert_eq!(functions[1].ret, None);
    }

    #[test]
    fn implicit_main_and_control_flow() {
        let functions = parse(
            "fn inc(n: int) = n + 1
             let total = 0; // count
             for i in range(1, 4) { total = inc(total) }
             for x in [1, 2,] { print(x) }
             while total > 0 { total = total - 1; }
             if true { return } else if false { return; } else { print(total) }",
        )
        .unwrap();
        assert_eq!(functions.len(), 2);
        let main = &functions[1];
        assert_eq!(main.name, "main");
        assert_eq!(main.body.len(), 5);
        let StmtKind::For(_, iter, body) = &main.body[1].kind else {
            panic!()
        };
        assert!(matches!(&iter.kind, ExprKind::Call(name, _) if name == "range"));
        assert!(matches!(body[0].kind, StmtKind::Assign(..)));
        assert!(matches!(main.body[3].kind, StmtKind::While(..)));
        let StmtKind::If(_, yes, no) = &main.body[4].kind else {
            panic!()
        };
        assert!(matches!(yes[0].kind, StmtKind::Return(None)));
        assert!(matches!(no[0].kind, StmtKind::If(..)));
    }

    #[test]
    fn precedence_and_distinct_byte_offsets() {
        let src = "// 🌏\n-f([2, 3])[0] * 4 + 5";
        let program = parse(src).unwrap();
        let StmtKind::Expr(sum) = &program[0].body[0].kind else {
            panic!()
        };
        let ExprKind::Binary(op, product, five) = &sum.kind else {
            panic!()
        };
        assert_eq!(op, "+");
        let ExprKind::Binary(op, neg, four) = &product.kind else {
            panic!()
        };
        assert_eq!(op, "*");
        let ExprKind::Unary(_, index) = &neg.kind else {
            panic!()
        };
        let ExprKind::Index(call, zero) = &index.kind else {
            panic!()
        };
        let ExprKind::Call(_, args) = &call.kind else {
            panic!()
        };
        let ExprKind::Array(items) = &args[0].kind else {
            panic!()
        };
        for (expr, token) in [
            (sum, "+"),
            (product.as_ref(), "*"),
            (five, "5"),
            (four, "4"),
            (neg, "-"),
            (index, "[0"),
            (zero, "0"),
            (call, "f"),
            (&args[0], "[2"),
            (&items[0], "2"),
            (&items[1], "3"),
        ] {
            assert_eq!(expr.pos, src.find(token).unwrap());
        }
    }

    #[test]
    fn strings_preserve_unicode_comments_and_nuls() {
        let program = parse(r#""héllo\0世//界\n\t\r\\\"" // comment"#).unwrap();
        let StmtKind::Expr(expr) = &program[0].body[0].kind else {
            panic!()
        };
        assert!(matches!(&expr.kind, ExprKind::Str(s) if s == "héllo\0世//界\n\t\r\\\""));
    }

    #[test]
    fn main_forms_and_empty_input() {
        for src in ["", "// empty", "fn main() -> void {}"] {
            let program = parse(src).unwrap();
            assert_eq!(program.len(), 1);
            assert_eq!(program[0].name, "main");
            assert!(program[0].body.is_empty());
        }
        for src in ["print(1); fn main() {}", "fn main() {} print(1)"] {
            assert_eq!(parse(src).unwrap_err().code, "E_MAIN");
        }
    }

    #[test]
    fn reports_lexical_and_syntax_errors_at_the_bad_token() {
        for (src, offset) in [
            (r#""π\q""#, 3),
            ("\"unfinished", 0),
            ("let x = 🐛", 8),
            ("9223372036854775808", 0),
            ("fn f(x) {}", 6),
            ("if true {", 9),
            ("[1, 2", 5),
            ("x +", 3),
        ] {
            let err = parse(src).unwrap_err();
            assert_eq!(err.pos, offset, "{src}: {}", err.msg);
        }
        assert!(parse("-9223372036854775808").is_ok());
        assert!(parse(&"(".repeat(1000)).is_err());
    }

    #[test]
    fn choose_is_right_associative_and_weaker_than_or() {
        let source = "a || b ? 1 : c ? 2 : 3";
        let program = parse(source).unwrap();
        let StmtKind::Expr(outer) = &program[0].body[0].kind else {
            panic!()
        };
        let ExprKind::Choose(cond, yes, no) = &outer.kind else {
            panic!()
        };
        assert_eq!(outer.pos, source.find('?').unwrap());
        assert!(matches!(&cond.kind, ExprKind::Binary(op, _, _) if op == "||"));
        assert!(matches!(yes.kind, ExprKind::Int(1)));
        assert_eq!(no.pos, source.rfind('?').unwrap());
        assert!(matches!(no.kind, ExprKind::Choose(..)));
        assert!(parse("ok ? a ? b : c : d").is_ok());
        assert!(parse("a ? b").is_err());
        assert!(parse("a ? : b").is_err());
    }

    #[test]
    fn reductions_are_distinct_from_regular_calls() {
        let source = "let y = sum(x * 2 for x in arr if x > 0);
                      min(x for x in range(1, 4)); max(x for x in [1, 2]);
                      sum(arr); max(0, n)";
        let program = parse(source).unwrap();
        let body = &program[0].body;
        let StmtKind::Let(_, _, sum) = &body[0].kind else {
            panic!()
        };
        let ExprKind::Reduce(op, projected, var, input, Some(filter)) = &sum.kind else {
            panic!()
        };
        assert_eq!(op, "sum");
        assert_eq!(var, "x");
        for (expr, token) in [
            (sum, "sum"),
            (projected.as_ref(), "*"),
            (input, "arr"),
            (filter, ">"),
        ] {
            assert_eq!(expr.pos, source.find(token).unwrap());
        }
        for (stmt, name) in body[1..3].iter().zip(["min", "max"]) {
            let StmtKind::Expr(expr) = &stmt.kind else {
                panic!()
            };
            assert!(matches!(&expr.kind, ExprKind::Reduce(op, _, _, _, None) if op == name));
        }
        for stmt in &body[3..] {
            let StmtKind::Expr(expr) = &stmt.kind else {
                panic!()
            };
            assert!(matches!(expr.kind, ExprKind::Call(..)));
        }
        for bad in [
            "foo(x for x in a)",
            "sum(x, y for y in a)",
            "max(x for x in a, 0)",
            "sum(x for x in a if)",
            "(x for x in a)",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn compound_assignments_preserve_rhs_and_distinct_positions() {
        for op in ["+", "-", "*", "/", "%"] {
            let source = format!("x {op}= ok ? 1 : 2");
            let program = parse(&source).unwrap();
            let StmtKind::Assign(target, compound, value) = &program[0].body[0].kind else {
                panic!()
            };
            assert!(matches!(&target.kind, ExprKind::Var(v) if v == "x"));
            assert_eq!(compound.as_deref(), Some(op));
            assert!(matches!(value.kind, ExprKind::Choose(..)));
            assert_eq!(value.pos, source.find('?').unwrap());
        }
        // Field and map targets assign; comparisons of them do not.
        for source in ["j.device = 2", "j.device += 1", "m[\"k\"] = 1", "a.b[0].c <<= 1"] {
            let program = parse(source).unwrap();
            assert!(matches!(program[0].body[0].kind, StmtKind::Assign(..)), "{source}");
        }
        for source in ["j.device == 2", "m[\"k\"] <= 1", "a.b < c"] {
            let program = parse(source).unwrap();
            assert!(matches!(program[0].body[0].kind, StmtKind::Expr(_)), "{source}");
        }
    }

    #[test]
    fn records_and_maps_parse() {
        let module = parse_module(
            "record Jid { user: str, device: int }\n\
             record Node { tag: str, attrs: {str: str}, kids: [Node] }\n\
             let j = Jid{user: \"628\", device: 0}\n\
             let m: {str: int} = {}\n\
             let n = Node{tag: \"iq\", attrs: {\"id\": \"1\"}, kids: []}\n\
             print(j.user + str(m[\"x\"]) + n.kids[0].tag)\n\
             if true { print(j.device) }",
        )
        .unwrap();
        assert_eq!(module.records.len(), 2);
        assert_eq!(module.records[0].fields.len(), 2);
        assert_eq!(
            module.records[1].fields[1].1,
            Type::Map(Box::new(Type::Str))
        );
        assert_eq!(
            module.records[1].fields[2].1,
            Type::Array(Box::new(Type::Record("Node".into())))
        );
        // A block after a condition is not swallowed as a record literal.
        assert!(parse("let ok = true\nif ok { print(1) }").is_ok());
        assert!(parse("record Empty {}").is_err());
        // `record` stays usable as a variable/parameter name.
        assert!(parse(
            "record Node { tag: str }\nfn size(record: bytes) = len(record)\n\
             let record = Node{tag: \"iq\"}\nprint(record.tag)"
        )
        .is_ok());
        assert!(parse("fn f(m: {int: str}) {}").is_err());
    }

    #[test]
    fn float_literals_parse_and_field_access_survives() {
        let program = parse("let a = 1.5\nlet b = 2e3\nlet c = 1.25e-2\nprint(a + b + c)").unwrap();
        let body = &program[0].body;
        for (stmt, want) in body[..3].iter().zip([1.5, 2000.0, 0.0125]) {
            let StmtKind::Let(_, _, expr) = &stmt.kind else { panic!() };
            assert!(matches!(expr.kind, ExprKind::Float(v) if v == want));
        }
        assert!(parse("print(1.user)").is_ok());
        assert!(parse("let x: float = 1.5").is_ok());
        assert!(parse("print(1e999)").is_err());
        assert!(parse("print(1.5.2)").is_err());
        assert!(parse("print(0xefcdab89 + 0o600)").is_ok());
    }

    #[test]
    fn extern_declarations_parse() {
        let module = parse_module(
            "extern \"m\" fn sqrt(x: float) -> float\n\
             extern \"SDL2\" fn SDL_Init(flags: int) -> int\n\
             extern fn strcmp(a, b: str) -> int\n\
             extern \"SDL2\" fn SDL_Quit()\n\
             print(sqrt(16.0))",
        )
        .unwrap();
        assert_eq!(module.externs.len(), 4);
        assert_eq!(module.externs[0].lib.as_deref(), Some("m"));
        assert_eq!(module.externs[0].ret, Type::Float);
        assert_eq!(module.externs[2].lib, None);
        assert_eq!(module.externs[2].args.len(), 2);
        assert_eq!(module.externs[3].ret, Type::Void);
        assert!(parse_module("extern \"m\" sqrt(x: float)").is_err());
        assert!(parse_module("extern fn f(x: int) { return }").is_err());
    }


    #[test]
    fn underscore_digit_separators() {
        let program = parse("let a = 12_500\nlet b = 0xFF_FF\nlet c = 1_000.5\nprint(a + b)").unwrap();
        let body = &program[0].body;
        assert!(matches!(&body[0].kind, StmtKind::Let(_, _, e) if matches!(e.kind, ExprKind::Int(12500))));
        assert!(matches!(&body[1].kind, StmtKind::Let(_, _, e) if matches!(e.kind, ExprKind::Int(65535))));
        assert!(matches!(&body[2].kind, StmtKind::Let(_, _, e) if matches!(e.kind, ExprKind::Float(v) if v == 1000.5)));
    }

    #[test]
    fn dump_is_stable_indented_text() {
        let module = parse_module(
            "fn total(xs: [int]) -> int = sum(xs)\nlet price = 12_500\nif price >= 100 { print(total([1, 2])) }",
        )
        .unwrap();
        assert_eq!(
            dump_module(&module),
            "module\n  fn total\n    param xs [int]\n    returns int\n    body\n      return\n        call sum\n          var xs\n  toplevel\n    let price\n      int 12500\n    if\n      binary >=\n        var price\n        int 100\n      then\n        expr\n          call print\n            call total\n              array\n                int 1\n                int 2\n      else\n"
        );
        // A written main is a function; an empty file is empty toplevel.
        assert!(dump_module(&parse_module("fn main() {}").unwrap()).contains("  fn main\n"));
        assert_eq!(dump_module(&parse_module("").unwrap()), "module\n  toplevel\n");
    }

    #[test]
    fn dump_float_matches_runtime_printing() {
        for (value, want) in [
            (1.5, "1.5"),
            (144.0, "144.0"),
            (2000.0, "2000.0"),
            (0.1 + 0.2, "0.3"),
            (1e20, "1e+20"),
            (0.00001, "1e-05"),
            (123456789.0, "123456789.0"),
            (-2.5, "-2.5"),
        ] {
            assert_eq!(dump_float(value), want, "{value}");
        }
    }

    #[test]
    fn bounds_recursive_nesting_but_not_flat_chains_or_lists() {
        // Flat chains parse at any length: binary, postfix index,
        // and coalesce operands are collected iteratively.
        for source in [
            format!("x{}", "+1".repeat(5000)),
            format!("x{}", "[0]".repeat(5000)),
            format!("x{}", ".field".repeat(5000)),
            format!("x{}", " ?? y".repeat(5000)),
            format!("[{}]", "f(1+2),".repeat(1000)),
        ] {
            assert!(parse(&source).is_ok(), "flat chain must parse");
        }
        // True nesting still rejects with a clear parse error.
        for source in [
            format!("{}x{}", "(".repeat(50), "+1+1+1)".repeat(50)),
            format!("{}0", "ok ? 1 : ".repeat(1000)),
            format!("{}0{}", "(".repeat(1000), ")".repeat(1000)),
            format!("{}0{}", "sum(".repeat(1000), " for x in arr)".repeat(1000)),
            format!("{}arr{}", "sum(x for x in ".repeat(1000), ")".repeat(1000)),
            format!("{}{}", "if true {".repeat(1000), "}".repeat(1000)),
            format!("{}x", "!".repeat(1000)),
            format!("{}x{}", "f(".repeat(1000), ")".repeat(1000)),
        ] {
            let error = parse(&source).unwrap_err();
            assert_eq!(error.code, "E_PARSE");
            assert!(error.msg.contains("nesting"), "{}", error.msg);
        }
    }

    #[test]
    fn long_chain_clone_and_drop_do_not_recurse() {
        let program = parse(&format!("print(1{})", " + 1".repeat(20000))).unwrap();
        let cloned = program.clone();
        drop(cloned);
        drop(program);
    }
}
