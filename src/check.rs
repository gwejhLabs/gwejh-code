use crate::syntax::*;
use std::collections::HashMap;
use std::fmt;

/// Generic instantiation convergence bounds, mirrored by the
/// self-hosted checker/emitters (parselib.gw): at most 64
/// monomorphization rounds, nested type depth 48 (the
/// parser depth limit), one type argument at most 4096
/// bytes of type text, and a bounded program size, so a
/// recursively growing generic (wrap[T](x) calling
/// wrap([x]), or a record field naming Box[[T]])
/// refuses with E216 instead of expanding until memory
/// runs out. The C emitter only ever sees the
/// monomorphized program this checker produced, and every
/// Rust emit path checks first, so the bound lives here.
const GENERIC_ROUND_LIMIT: usize = 64;
const GENERIC_TYPE_DEPTH_LIMIT: usize = 48;
const GENERIC_TYPE_BYTE_LIMIT: usize = 4096;
const GENERIC_PROGRAM_LIMIT: usize = 4096;

fn generic_convergence_error(pos: usize) -> Error {
    Error::new(
        pos,
        "E216",
        "generic instantiation did not converge (recursive generic call with growing types?)",
    )
}

/// Nested depth of a type: containers and generic record
/// arguments count one level each.
fn type_depth(ty: &Type) -> usize {
    match ty {
        Type::Array(inner) | Type::Map(inner) | Type::Optional(inner) | Type::Ptr(inner) => {
            1 + type_depth(inner)
        }
        Type::Tuple(items) => 1 + items.iter().map(type_depth).max().unwrap_or(0),
        Type::Func(params, ret) => {
            1 + params
                .iter()
                .map(type_depth)
                .chain(std::iter::once(type_depth(ret)))
                .max()
                .unwrap_or(0)
        }
        Type::Result(ok, err) => 1 + type_depth(ok).max(type_depth(err)),
        Type::Record(name) => match split_mangled(name) {
            Some((_, args)) => 1 + args.iter().map(type_depth).max().unwrap_or(0),
            None => 0,
        },
        _ => 0,
    }
}

/// Whether concrete type arguments stay inside the
/// convergence bounds. The byte bound is what stops a
/// tuple-expanding generic, whose depth grows by one per
/// level while its type text doubles.
fn generic_args_converge(args: &[Type]) -> bool {
    args.iter().all(|arg| {
        type_depth(arg) <= GENERIC_TYPE_DEPTH_LIMIT
            && arg.to_string().len() <= GENERIC_TYPE_BYTE_LIMIT
    })
}

#[derive(Debug, Default)]
pub struct Types {
    pub expr: HashMap<(String, usize), Type>,
    pub ret: HashMap<String, Type>,
    pub records: Vec<RecordDecl>,
    pub enums: Vec<EnumDecl>,
    pub signatures: HashMap<String, Vec<Type>>,
    pub coerced: std::collections::HashSet<(String, usize)>,
    pub local_calls: HashMap<(String, usize), Type>,
    pub consts: HashMap<String, ConstValue>,
    pub externs: Vec<ExternDecl>,
    /// Closure captures per lambda: (name, type) in slot order.
    pub captures: HashMap<String, Vec<(String, Type)>>,
    /// Locals boxed into heap cells because a closure captures them,
    /// per enclosing function name.
    pub boxed: HashMap<String, Vec<String>>,
    pub checked_fns: std::collections::HashSet<String>,
    /// Final program after generic instantiation (monomorphization);
    /// generic templates are removed, concrete clones added.
    pub program: Vec<Function>,
    /// Generic call sites in one checking pass: (function, pos) -> mangled name.
    /// Expression types are keyed the same way, because instantiated
    /// generic clones share source positions with their template.
    pub generic_calls: HashMap<(String, usize), String>,
    /// Instantiations to create: (template name, concrete type arguments).
    pub generic_insts: Vec<(String, Vec<Type>)>,
    /// Subtype/interface conversions: (function, pos) -> (from, to).
    pub coerce: HashMap<(String, usize), (Type, Type)>,
    /// spawn() call sites: (function, pos) -> closure return type.
    pub spawn_sites: HashMap<(String, usize), Type>,
    /// Function-value bindings visible at a lambda definition
    /// site, for the spawn data-race check: local name -> the
    /// lambdas/named functions it may hold (None = unknown).
    pub closure_env: HashMap<String, HashMap<String, Vec<Option<String>>>>,
    /// Strict-effects reports per checked function:
    /// (name, pos, declared needs, used effects). Validated for
    /// unused declarations at the end of a checking pass.
    pub strict_reports: Vec<(String, usize, Vec<String>, Vec<String>)>,
}

/// Checker options. The default is the historical behaviour:
/// `needs` declarations are opt-in and only declared functions
/// are held to them. `strict_effects` (the `--strict-effects`
/// flag) makes every function declare exactly the effects it
/// uses, transitively; `exempt_fns` names library functions
/// (the std: modules) whose bodies are not held to a
/// declaration, while callers are still charged the effects
/// inferred from those bodies.
#[derive(Debug, Default, Clone)]
pub struct CheckOptions {
    pub strict_effects: bool,
    pub exempt_fns: std::collections::HashSet<String>,
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Int => f.write_str("int"),
            Type::Float => f.write_str("float"),
            Type::Bool => f.write_str("bool"),
            Type::Str => f.write_str("str"),
            Type::Bytes => f.write_str("bytes"),
            Type::Array(item) => write!(f, "[{item}]"),
            Type::Record(name) => f.write_str(name),
            Type::Map(value) => write!(f, "{{str:{value}}}"),
            Type::Optional(inner) => write!(f, "{inner}?"),
            Type::Tuple(items) => {
                f.write_str("(")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 { f.write_str(", ")?; }
                    write!(f, "{item}")?;
                }
                f.write_str(")")
            }
            Type::Enum(name) => f.write_str(name),
            Type::Func(params, ret) => {
                f.write_str("fn(")?;
                for (i, param) in params.iter().enumerate() {
                    if i > 0 { f.write_str(", ")?; }
                    write!(f, "{param}")?;
                }
                write!(f, ") -> {ret}")
            }
            Type::Result(ok, err) => {
                if **err == Type::Str { write!(f, "{ok}!") } else { write!(f, "({ok}, {err})!") }
            }
            Type::Ptr(inner) => {
                if **inner == Type::Void { f.write_str("ptr") } else { write!(f, "ptr[{inner}]") }
            }
            Type::Void => f.write_str("void"),
        }
    }
}

fn builtin_effect(name: &str) -> Option<&'static str> {
    Some(match name {
        "read_file" | "write_file" | "write_file_atomic" | "append_file"
        | "exists" | "list_dir" | "mkdir" | "remove_file" | "rename_file"
        | "file_size" | "is_dir" | "read_bytes" | "write_bytes" => "fs",
        "tcp_connect" | "tcp_listen" | "tcp_accept" | "tcp_send"
        | "tcp_recv" | "tcp_recv_timeout" | "tcp_close" | "udp_bind"
        | "udp_send" | "udp_recv" | "https_request" | "fd_poll"
        | "tcp_reactor_new" | "tcp_reactor_add" | "tcp_reactor_mod"
        | "tcp_reactor_del" | "tcp_reactor_wait" | "tcp_reactor_close"
        | "tcp_recv_nb" => "net",
        "now_ms" | "sleep_ms" | "yield_now" | "now_s" | "date_now" => "clock",
        "env_get" | "args" | "cwd" | "exit" => "env",
        "run_cmd" => "process",
        "random_int" | "random_float" | "random_bytes" | "uuid" => "random",
        "print" | "input" | "read_key" | "term_raw" | "write_str" => "io",
        _ => return None,
    })
}

/// The effect vocabulary, in canonical order. `pure` stands
/// alone and means no effects. `time` and `subprocess` are
/// accepted spellings of `clock` and `process`.
const EFFECTS: [&str; 7] = ["fs", "net", "clock", "env", "process", "random", "io"];

fn normalize_effect(name: &str) -> &str {
    match name {
        "time" => "clock",
        "subprocess" => "process",
        other => other,
    }
}

/// Declared needs of a function, normalized and deduplicated.
/// `pure` anywhere declares the empty set, even beside other
/// effects (strict mode rejects that spelling up front in
/// validate_needs; the historical checker reads it as pure,
/// like the self-hosted checker).
fn declared_effects(f: &Function) -> Vec<String> {
    if f.needs.iter().any(|name| normalize_effect(name) == "pure") {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for name in &f.needs {
        let effect = normalize_effect(name);
        if effect != "pure" && !out.iter().any(|e| e == effect) {
            out.push(effect.to_string());
        }
    }
    out
}

/// Strict-mode builtin effects: a superset of `builtin_effect`
/// covering every builtin that touches the outside world, so a
/// strict function cannot slip an effect past the table through
/// a less common spelling (`rand_int`, `env_set`, `copy_file`,
/// `run_cmd_input`, ...). The historical table above stays the
/// non-strict one, so default checking is unchanged. Pure
/// conversions (`format_wib`, `date_parts`, `duration_str`),
/// memory management (`gc_*`, `arena_*`, `ptr_*`), and the
/// concurrency surface (`spawn`, `channel`, `select_recv`,
/// channel/future methods) carry no effect: there is no
/// vocabulary word for them, and a spawned closure is charged
/// at its reference site instead.
fn builtin_effect_strict(name: &str) -> Option<&'static str> {
    if let Some(effect) = builtin_effect(name) {
        return Some(effect);
    }
    Some(match name {
        "is_file" | "copy_file" | "delete_file" | "make_dir" | "chmod_file"
        | "file_mode" | "write_bytes_atomic" => "fs",
        "tcp_connect_timeout" | "tcp_poll" | "fd_poll_write" | "tcp_send_nb"
        | "tcp_set_nonblocking" | "tcp_port" => "net",
        "now" | "wall_ms" => "clock",
        "env" | "env_has" | "env_set" | "home_dir" | "temp_dir" => "env",
        "run_cmd_input" => "process",
        "rand_bytes" | "rand_int" | "rand_float" | "choice" | "shuffle" => "random",
        "assert" | "assert_eq" | "test_new" | "test_check" | "test_done" => "io",
        _ => return None,
    })
}

fn core_builtin(name: &str) -> bool {
    matches!(name, "print" | "len" | "sum" | "min" | "max" | "cumsum" | "range" | "str"
        | "int" | "float" | "bool" | "bytes" | "append" | "slice")
}

fn builtin(name: &str) -> bool {
    matches!(
        name,
        "print" | "len" | "sum" | "min" | "max" | "cumsum" | "range" | "str" | "int" | "float"
            | "bytes" | "hex" | "unhex" | "slice" | "append" | "args" | "input" | "env"
            | "exit" | "now" | "sleep_ms" | "yield_now" | "read_file" | "write_file" | "append_file"
            | "read_bytes" | "write_bytes" | "exists" | "rand_bytes" | "sha256" | "sha512"
            | "hmac_sha256" | "hkdf_sha256" | "aes_gcm_encrypt" | "aes_gcm_decrypt"
            | "aes_cbc_encrypt" | "aes_cbc_decrypt" | "x25519_secret" | "x25519_public"
            | "x25519_shared" | "tcp_connect" | "tcp_listen" | "tcp_accept" | "tcp_send"
            | "tcp_recv" | "tcp_close" | "contains" | "starts_with" | "ends_with"
            | "index_of" | "substr" | "map_has" | "map_get" | "map_keys" | "map_values" | "map_del"
            | "aes_gcm_decrypt_try" | "aes_cbc_decrypt_try" | "chmod_file" | "rename_file"
            | "delete_file" | "file_mode" | "make_dir" | "write_file_atomic"
            | "write_bytes_atomic" | "now_ms" | "tcp_connect_timeout" | "tcp_poll"
            | "fd_poll" | "fd_poll_write" | "tcp_recv_timeout" | "tcp_send_nb"
            | "tcp_set_nonblocking" | "tcp_port" | "tcp_reactor_new"
            | "tcp_reactor_add" | "tcp_reactor_mod" | "tcp_reactor_del"
            | "tcp_reactor_wait" | "tcp_reactor_close" | "tcp_recv_nb"
            | "zlib_compress" | "zlib_decompress"
            | "gzip_compress" | "gzip_decompress" | "arena_mark" | "arena_reset"
            | "arena_used" | "gc_collect" | "gc_stats" | "gc_set_threshold" | "https_request" | "ptr_null" | "ptr_alloc" | "ptr_free" | "ptr_from_int" | "ptr_to_int" | "ptr_read_int" | "ptr_write_int" | "ptr_read_byte" | "ptr_write_byte" | "ptr_read_ptr" | "ptr_write_ptr" | "ptr_read_float" | "ptr_write_float" | "str_ptr" | "ptr_str" | "ptr_is_null" | "chr" | "ord" | "term_raw" | "read_key" | "write_str"
            | "regex_match" | "regex_find" | "regex_find_all" | "regex_replace" | "regex_split"
            | "regex_valid" | "split" | "join" | "trim" | "trim_start" | "trim_end" | "lower"
            | "upper" | "replace" | "repeat" | "pad_start" | "pad_end" | "sort" | "reverse"
            | "array_contains" | "array_index" | "unique" | "concat" | "first_opt" | "last_opt"
            | "get_or" | "map_clear" | "map_merge" | "floor" | "ceil" | "round" | "trunc"
            | "sqrt" | "pow" | "abs" | "sign" | "clamp" | "log" | "exp" | "sin" | "cos" | "tan"
            | "asin" | "acos" | "atan" | "atan2" | "pi" | "e" | "rand_int" | "rand_float"
            | "choice" | "shuffle" | "wall_ms" | "format_wib" | "format_utc7" | "date_parts" | "parse_date"
            | "json_valid" | "json_get_str" | "json_get_int" | "json_get_float" | "json_get_bool"
            | "json_keys" | "json_len" | "json_stringify" | "json_escape" | "base64_encode"
            | "base64_decode" | "url_encode" | "url_decode" | "crc32" | "sha1" | "md5"
            | "path_join" | "path_basename" | "path_dirname" | "path_extname" | "list_dir"
            | "is_dir" | "is_file" | "file_size" | "copy_file" | "cwd" | "home_dir" | "temp_dir"
            | "env_get" | "env_has" | "env_set" | "run_cmd" | "run_cmd_input" | "assert"
            | "assert_eq" | "format" | "bool" | "type_name" | "is_none" | "unwrap_or"
            | "json_parse" | "json_null" | "json_bool" | "json_int" | "json_float" | "json_str"
            | "json_array" | "json_object" | "json_push" | "json_set" | "json_kind" | "json_get"
            | "json_at" | "json_as_str_or" | "json_as_int_or" | "json_as_float_or" | "json_as_bool_or"
            | "log10" | "hypot" | "is_nan" | "is_inf" | "is_finite" | "gcd" | "count_substr"
            | "split_ws" | "parse_int_try" | "parse_float_try" | "path_stem" | "path_clean"
            | "path_is_absolute" | "path_is_within" | "test_new" | "test_check" | "test_done"
            | "duration_str" | "epoch_from_parts" | "iso8601" | "spawn" | "channel"
            | "select_recv"
    )
}

fn validate_type(
    ty: &Type,
    pos: usize,
    records: &HashMap<&str, &RecordDecl>,
    enums: &HashMap<&str, &EnumDecl>,
) -> Result<Type, Error> {
    validate_type_params(ty, pos, records, enums, &[])
}

fn validate_type_params(
    ty: &Type,
    pos: usize,
    records: &HashMap<&str, &RecordDecl>,
    enums: &HashMap<&str, &EnumDecl>,
    allowed: &[String],
) -> Result<Type, Error> {
    fn inner(
        ty: &Type,
        pos: usize,
        records: &HashMap<&str, &RecordDecl>,
        enums: &HashMap<&str, &EnumDecl>,
        allowed: &[String],
        top: bool,
    ) -> Result<Type, Error> {
        Ok(match ty {
            Type::Array(item) => {
                if **item == Type::Void || matches!(**item, Type::Tuple(_)) {
                    return Err(Error::new(pos, "E203", "void/tuple cannot be stored in an array"));
                }
                Type::Array(Box::new(inner(item, pos, records, enums, allowed, false)?))
            }
            Type::Map(item) => {
                if **item == Type::Void || matches!(**item, Type::Tuple(_)) {
                    return Err(Error::new(pos, "E203", "void/tuple cannot be stored in a map"));
                }
                Type::Map(Box::new(inner(item, pos, records, enums, allowed, false)?))
            }
            Type::Optional(item) => {
                if matches!(**item, Type::Void | Type::Tuple(_) | Type::Optional(_)) {
                    return Err(Error::new(pos, "E203", "optional cannot wrap void, tuple or optional"));
                }
                Type::Optional(Box::new(inner(item, pos, records, enums, allowed, false)?))
            }
            Type::Result(ok, err) => {
                if matches!(**ok, Type::Void | Type::Tuple(_)) || matches!(**err, Type::Void | Type::Tuple(_)) {
                    return Err(Error::new(pos, "E203", "result cannot wrap void or tuple"));
                }
                Type::Result(
                    Box::new(inner(ok, pos, records, enums, allowed, false)?),
                    Box::new(inner(err, pos, records, enums, allowed, false)?),
                )
            }
            Type::Tuple(items) => {
                if !top {
                    return Err(Error::new(pos, "E203", "tuple can only be a variable, parameter or return type; use a record inside collections"));
                }
                let mut out = Vec::new();
                for item in items {
                    if matches!(item, Type::Void | Type::Tuple(_)) {
                        return Err(Error::new(pos, "E203", "tuple cannot contain void or tuple"));
                    }
                    out.push(inner(item, pos, records, enums, allowed, false)?);
                }
                Type::Tuple(out)
            }
            Type::Func(params, ret) => Type::Func(
                params.iter().map(|p| inner(p, pos, records, enums, allowed, false)).collect::<Result<_, _>>()?,
                Box::new(inner(ret, pos, records, enums, allowed, false)?),
            ),
            Type::Record(name) if allowed.iter().any(|p| p == name) => Type::Record(name.clone()),
            Type::Record(name)
                if split_mangled(name).is_some_and(|(base, args)| {
                    records
                        .get(base)
                        .is_some_and(|d| d.type_params.len() == args.len())
                        && args.iter().all(|a| {
                            inner(a, pos, records, enums, allowed, false).is_ok()
                        })
                }) =>
            {
                Type::Record(name.clone())
            }
            Type::Record(name) if enums.contains_key(name.as_str()) => Type::Enum(name.clone()),
            Type::Record(name)
                if records.get(name.as_str()).is_some_and(|d| {
                    !d.type_params.is_empty()
                        && !d.type_params.iter().all(|p| allowed.contains(p))
                }) =>
            {
                let decl = records[name.as_str()];
                return Err(Error::new(
                    pos,
                    "E216",
                    format!(
                        "record '{name}' is generic; write {name}[{}]",
                        decl.type_params.join(", ")
                    ),
                ));
            }
            Type::Record(name) if !records.contains_key(name.as_str()) => {
                return Err(Error::new(
                    pos,
                    "E216",
                    format!("unknown type '{name}'; declare it with `record {name} {{ ... }}` or `enum {name} {{ ... }}`"),
                ))
            }
            other => other.clone(),
        })
    }
    inner(ty, pos, records, enums, allowed, true)
}

// Resolve a const value: a literal, a negated numeric literal, or a
// reference to another const. Anything else is rejected so a const is
// always inlinable and never runs code at startup.
fn const_value(
    decl: &ConstDecl,
    decls: &HashMap<&str, &ConstDecl>,
    resolved: &mut HashMap<String, ConstValue>,
) -> Result<ConstValue, Error> {
    // Walk a reference chain iteratively with memoisation: a generated
    // file with tens of thousands of chained consts must neither
    // overflow the compiler stack nor resolve in quadratic time.
    // Every const on the chain is annotation-checked and memoised.
    let mut chain: Vec<&ConstDecl> = Vec::new();
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut current = decl;
    let value = loop {
        if let Some(value) = resolved.get(&current.name) {
            break value.clone();
        }
        if !seen.insert(current.name.as_str()) {
            return Err(Error::new(
                current.pos,
                "E219",
                format!("const '{}' refers to itself", current.name),
            ));
        }
        chain.push(current);
        match &current.value.kind {
            ExprKind::Var(name) => {
                current = decls.get(name.as_str()).ok_or_else(|| {
                    Error::new(
                        current.value.pos,
                        "E219",
                        format!(
                            "const '{}' refers to unknown const '{name}'",
                            current.name
                        ),
                    )
                })?;
            }
            ExprKind::Int(n) => break ConstValue::Int(*n),
            ExprKind::Float(v) => break ConstValue::Float(*v),
            ExprKind::Bool(b) => break ConstValue::Bool(*b),
            ExprKind::Str(text) => break ConstValue::Str(text.clone()),
            ExprKind::Unary(op, operand) if op == "-" => match &operand.kind {
                ExprKind::Int(n) => {
                    break ConstValue::Int(n.checked_neg().ok_or_else(|| {
                        Error::new(current.pos, "E219", "const value out of range")
                    })?)
                }
                ExprKind::Float(v) => break ConstValue::Float(-v),
                _ => {
                    return Err(Error::new(
                        current.pos,
                        "E219",
                        format!("const '{}' must be a literal", current.name),
                    ))
                }
            },
            _ => {
                return Err(Error::new(
                    current.pos,
                    "E219",
                    format!(
                        "const '{}' must be an int, float, bool or str literal",
                        current.name
                    ),
                ))
            }
        }
    };
    for link in chain {
        if let Some(want) = &link.ty {
            if *want != value.ty() {
                return Err(Error::new(
                    link.pos,
                    "E219",
                    format!(
                        "const '{}': expected {want}, got {}",
                        link.name,
                        value.ty()
                    ),
                ));
            }
        }
        resolved.insert(link.name.clone(), value.clone());
    }
    Ok(value)
}

pub fn check(
    program: &[Function],
    decls: &[RecordDecl],
    enum_decls: &[EnumDecl],
    const_decls: &[ConstDecl],
    extern_decls: &[ExternDecl],
) -> Result<Types, Error> {
    check_with_options(program, decls, enum_decls, const_decls, extern_decls, &CheckOptions::default())
}

pub fn check_with_options(
    program: &[Function],
    decls: &[RecordDecl],
    enum_decls: &[EnumDecl],
    const_decls: &[ConstDecl],
    extern_decls: &[ExternDecl],
    options: &CheckOptions,
) -> Result<Types, Error> {
    let mut program: Vec<Function> = program.to_vec();
    let mut decls: Vec<RecordDecl> = decls.to_vec();
    expand_inheritance(&mut program, &mut decls)?;
    for _ in 0..GENERIC_ROUND_LIMIT {
        while expand_generic_records(&mut program, &mut decls)? {}
        let mut types = check_once(&program, &decls, enum_decls, const_decls, extern_decls, options)?;
        if types.generic_calls.is_empty() {
            // Templates never reach the emitter.
            program.retain(|f| f.type_params.is_empty());
            // Interface/trait declarations themselves never emit;
            // implementing records carry concrete method clones.
            let interfaces: std::collections::HashSet<String> = decls
                .iter()
                .filter(|d| d.is_interface)
                .map(|d| d.name.clone())
                .collect();
            program.retain(|f| {
                !f.name
                    .rsplit_once('.')
                    .is_some_and(|(base, _)| interfaces.contains(base))
            });
            types.records.retain(|d| d.type_params.is_empty());
            types.program = program;
            return Ok(types);
        }
        for f in program.iter_mut() {
            let name = f.name.clone();
            rewrite_generic_calls(&mut f.body, &name, &types.generic_calls);
        }
        for (template, args) in &types.generic_insts {
            if !generic_args_converge(args) {
                return Err(generic_convergence_error(0));
            }
            let mangled = mangle(template, args);
            if program.iter().any(|f| f.name == mangled) {
                continue;
            }
            let Some(source) = program.iter().find(|f| &f.name == template).cloned() else {
                continue;
            };
            let map: HashMap<String, Type> = source
                .type_params
                .iter()
                .cloned()
                .zip(args.iter().cloned())
                .collect();
            let mut clone = subst_function(&source, &map);
            clone.name = mangled;
            clone.type_params = Vec::new();
            program.push(clone);
        }
        if program.len() > GENERIC_PROGRAM_LIMIT {
            return Err(generic_convergence_error(0));
        }
    }
    Err(generic_convergence_error(0))
}

// ---- Generics by monomorphization ----
// `fn identity[T](x: T) -> T` and `record Box[T] { value: T }` are
// templates. A checking pass records each generic call site and the
// concrete type arguments inferred there; the wrapper below rewrites
// those call sites to mangled names (`identity[int]`), appends a
// substituted clone of the template, and checks again. Generic record
// instantiations named in types or literals (`Box[int]`) are expanded
// before each pass. Templates never reach the emitter.

pub(crate) fn split_mangled(name: &str) -> Option<(&str, Vec<Type>)> {
    let open = name.find('[')?;
    if !name.ends_with(']') {
        return None;
    }
    let base = &name[..open];
    let inner = &name[open + 1..name.len() - 1];
    let mut args = Vec::new();
    let mut rest = inner;
    loop {
        let (ty, tail) = parse_type_text(rest)?;
        args.push(ty);
        rest = tail.trim_start();
        if rest.is_empty() {
            break;
        }
        rest = rest.strip_prefix(',')?.trim_start();
    }
    Some((base, args))
}

fn parse_type_text(text: &str) -> Option<(Type, &str)> {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix('[') {
        let (item, rest) = parse_type_text(rest)?;
        let rest = rest.trim_start().strip_prefix(']')?;
        return Some(finish_type_text(Type::Array(Box::new(item)), rest));
    }
    if let Some(rest) = text.strip_prefix("{str:") {
        let (item, rest) = parse_type_text(rest)?;
        let rest = rest.trim_start().strip_prefix('}')?;
        return Some(finish_type_text(Type::Map(Box::new(item)), rest));
    }
    if let Some(rest) = text.strip_prefix("fn(") {
        let mut params = Vec::new();
        let mut rest = rest;
        if !rest.starts_with(')') {
            loop {
                let (ty, tail) = parse_type_text(rest)?;
                params.push(ty);
                rest = tail.trim_start();
                if let Some(tail) = rest.strip_prefix(',') {
                    rest = tail;
                } else {
                    break;
                }
            }
        }
        let rest = rest.strip_prefix(')')?.trim_start().strip_prefix("->")?;
        let (ret, rest) = parse_type_text(rest)?;
        return Some((Type::Func(params, Box::new(ret)), rest));
    }
    if text.starts_with('(') {
        // Tuple, or `(ok, err)!` result.
        let mut items = Vec::new();
        let mut rest = &text[1..];
        loop {
            let (ty, tail) = parse_type_text(rest)?;
            items.push(ty);
            rest = tail.trim_start();
            if let Some(tail) = rest.strip_prefix(',') {
                rest = tail;
            } else {
                break;
            }
        }
        let rest = rest.strip_prefix(')')?;
        if let Some(rest) = rest.strip_prefix('!') {
            if items.len() == 2 {
                let err = items.pop().unwrap();
                let ok = items.pop().unwrap();
                return Some((Type::Result(Box::new(ok), Box::new(err)), rest));
            }
            return None;
        }
        return Some(finish_type_text(Type::Tuple(items), rest));
    }
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    if end == 0 {
        return None;
    }
    let name = &text[..end];
    let rest = &text[end..];
    let base = match name {
        "int" => Type::Int,
        "float" => Type::Float,
        "bool" => Type::Bool,
        "str" => Type::Str,
        "bytes" => Type::Bytes,
        "void" => Type::Void,
        _ => {
            if let Some(rest) = rest.strip_prefix('[') {
                // Name[args]: find the matching close bracket.
                let mut depth = 1usize;
                let mut close = None;
                for (i, c) in rest.char_indices() {
                    match c {
                        '[' | '(' | '{' => depth += 1,
                        ']' | ')' | '}' => {
                            depth -= 1;
                            if depth == 0 {
                                close = Some(i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let close = close?;
                let mangled = format!("{name}[{}]", &rest[..close]);
                return Some(finish_type_text(Type::Record(mangled), &rest[close + 1..]));
            }
            Type::Record(name.to_string())
        }
    };
    Some(finish_type_text(base, rest))
}

fn finish_type_text(base: Type, rest: &str) -> (Type, &str) {
    if let Some(rest) = rest.strip_prefix('?') {
        (Type::Optional(Box::new(base)), rest)
    } else if let Some(rest) = rest.strip_prefix('!') {
        (Type::Result(Box::new(base), Box::new(Type::Str)), rest)
    } else {
        (base, rest)
    }
}

fn mangle(base: &str, args: &[Type]) -> String {
    format!(
        "{base}[{}]",
        args.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(",")
    )
}

fn subst_type(ty: &Type, map: &HashMap<String, Type>) -> Type {
    match ty {
        Type::Record(name) => {
            if let Some(concrete) = map.get(name) {
                return concrete.clone();
            }
            if let Some((base, args)) = split_mangled(name) {
                let args: Vec<Type> = args.iter().map(|a| subst_type(a, map)).collect();
                return Type::Record(mangle(base, &args));
            }
            ty.clone()
        }
        Type::Array(item) => Type::Array(Box::new(subst_type(item, map))),
        Type::Map(item) => Type::Map(Box::new(subst_type(item, map))),
        Type::Optional(item) => Type::Optional(Box::new(subst_type(item, map))),
        Type::Tuple(items) => {
            Type::Tuple(items.iter().map(|i| subst_type(i, map)).collect())
        }
        Type::Func(params, ret) => Type::Func(
            params.iter().map(|p| subst_type(p, map)).collect(),
            Box::new(subst_type(ret, map)),
        ),
        Type::Result(ok, err) => Type::Result(
            Box::new(subst_type(ok, map)),
            Box::new(subst_type(err, map)),
        ),
        other => other.clone(),
    }
}

fn subst_expr(e: &mut Expr, map: &HashMap<String, Type>) {
    // Explicit stack: a generic clone can hold a long flat chain.
    let mut stack: Vec<&mut Expr> = vec![e];
    while let Some(node) = stack.pop() {
        match &mut node.kind {
            ExprKind::Record(name, _) => {
                if let Type::Record(mangled) =
                    subst_type(&Type::Record(name.clone()), map)
                {
                    *name = mangled;
                }
            }
            ExprKind::Call(name, _) => {
                if let Some((base, type_args)) = split_mangled(name) {
                    let type_args: Vec<Type> =
                        type_args.iter().map(|a| subst_type(a, map)).collect();
                    *name = mangle(base, &type_args);
                }
            }
            _ => {}
        }
        expr_children_mut(node, &mut stack);
    }
}

fn subst_block(stmts: &mut [Stmt], map: &HashMap<String, Type>) {
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::Let(_, annotation, e) => {
                if let Some(ty) = annotation {
                    *ty = subst_type(ty, map);
                }
                subst_expr(e, map);
            }
            StmtKind::LetPattern(_, _, e) => subst_expr(e, map),
            StmtKind::Assign(target, _, e) => {
                subst_expr(target, map);
                subst_expr(e, map);
            }
            StmtKind::If(cond, yes, no) => {
                subst_expr(cond, map);
                subst_block(yes, map);
                subst_block(no, map);
            }
            StmtKind::IfLet(_, source, yes, no, _) => {
                subst_expr(source, map);
                subst_block(yes, map);
                subst_block(no, map);
            }
            StmtKind::While(cond, body) => {
                subst_expr(cond, map);
                subst_block(body, map);
            }
            StmtKind::For(_, source, body) | StmtKind::ForPair(_, _, source, body) => {
                subst_expr(source, map);
                subst_block(body, map);
            }
            StmtKind::Match(subject, cases, otherwise) => {
                subst_expr(subject, map);
                for (pattern, body) in cases {
                    subst_expr(pattern, map);
                    subst_block(body, map);
                }
                subst_block(otherwise, map);
            }
            StmtKind::Return(Some(e)) | StmtKind::Expr(e) | StmtKind::Throw(e) => {
                subst_expr(e, map)
            }
            StmtKind::TryCatch(body, _, ty, catch_body, finally_body) => {
                if let Some(ty) = ty {
                    *ty = subst_type(ty, map);
                }
                subst_block(body, map);
                subst_block(catch_body, map);
                subst_block(finally_body, map);
            }
            StmtKind::Provide(_, body) => subst_block(body, map),
            _ => {}
        }
    }
}

fn subst_function(f: &Function, map: &HashMap<String, Type>) -> Function {
    let mut clone = f.clone();
    clone.args = f
        .args
        .iter()
        .map(|(name, ty)| (name.clone(), subst_type(ty, map)))
        .collect();
    clone.ret = f.ret.as_ref().map(|ty| subst_type(ty, map));
    for default in clone.defaults.iter_mut().flatten() {
        subst_expr(default, map);
    }
    subst_block(&mut clone.body, map);
    clone
}

fn collect_type_names(ty: &Type, out: &mut Vec<String>) {
    match ty {
        Type::Record(name) => {
            if name.contains('[') {
                out.push(name.clone());
            }
            if let Some((_, args)) = split_mangled(name) {
                for arg in &args {
                    collect_type_names(arg, out);
                }
            }
        }
        Type::Array(item) | Type::Map(item) | Type::Optional(item) => {
            collect_type_names(item, out)
        }
        Type::Tuple(items) => items.iter().for_each(|i| collect_type_names(i, out)),
        Type::Func(params, ret) => {
            params.iter().for_each(|p| collect_type_names(p, out));
            collect_type_names(ret, out);
        }
        Type::Result(ok, err) => {
            collect_type_names(ok, out);
            collect_type_names(err, out);
        }
        _ => {}
    }
}

fn collect_expr_names(e: &Expr, out: &mut Vec<String>) {
    walk_expr_preorder(e, &mut |node| {
        if let ExprKind::Record(name, _) = &node.kind {
            if name.contains('[') {
                out.push(name.clone());
            }
        }
    });
}

fn collect_block_names(stmts: &[Stmt], out: &mut Vec<String>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let(_, annotation, e) => {
                if let Some(ty) = annotation {
                    collect_type_names(ty, out);
                }
                collect_expr_names(e, out);
            }
            StmtKind::LetPattern(_, _, e) => collect_expr_names(e, out),
            StmtKind::Assign(target, _, e) => {
                collect_expr_names(target, out);
                collect_expr_names(e, out);
            }
            StmtKind::If(cond, yes, no) => {
                collect_expr_names(cond, out);
                collect_block_names(yes, out);
                collect_block_names(no, out);
            }
            StmtKind::IfLet(_, source, yes, no, _) => {
                collect_expr_names(source, out);
                collect_block_names(yes, out);
                collect_block_names(no, out);
            }
            StmtKind::While(cond, body) => {
                collect_expr_names(cond, out);
                collect_block_names(body, out);
            }
            StmtKind::For(_, source, body) | StmtKind::ForPair(_, _, source, body) => {
                collect_expr_names(source, out);
                collect_block_names(body, out);
            }
            StmtKind::Match(subject, cases, otherwise) => {
                collect_expr_names(subject, out);
                for (pattern, body) in cases {
                    collect_expr_names(pattern, out);
                    collect_block_names(body, out);
                }
                collect_block_names(otherwise, out);
            }
            StmtKind::Return(Some(e)) | StmtKind::Expr(e) | StmtKind::Throw(e) => {
                collect_expr_names(e, out)
            }
            StmtKind::TryCatch(body, _, ty, catch_body, finally_body) => {
                if let Some(ty) = ty {
                    collect_type_names(ty, out);
                }
                collect_block_names(body, out);
                collect_block_names(catch_body, out);
                collect_block_names(finally_body, out);
            }
            StmtKind::Provide(_, body) => collect_block_names(body, out),
            _ => {}
        }
    }
}

// Expand every `Box[int]` named in the program into a concrete record
// declaration plus concrete method clones. Returns true if anything
// was added (nested instantiations may need another round).
fn expand_generic_records(
    program: &mut Vec<Function>,
    decls: &mut Vec<RecordDecl>,
) -> Result<bool, Error> {
    let mut candidates: Vec<String> = Vec::new();
    for f in program.iter() {
        for (_, ty) in &f.args {
            collect_type_names(ty, &mut candidates);
        }
        if let Some(ret) = &f.ret {
            collect_type_names(ret, &mut candidates);
        }
        collect_block_names(&f.body, &mut candidates);
    }
    for decl in decls.iter() {
        for (_, ty) in &decl.fields {
            collect_type_names(ty, &mut candidates);
        }
    }
    // Candidates still mentioning a type parameter (Box[U] inside a
    // generic method) expand later, once substitution makes them
    // concrete.
    let placeholders: std::collections::HashSet<String> = program
        .iter()
        .flat_map(|f| f.type_params.iter().cloned())
        .chain(decls.iter().flat_map(|d| d.type_params.iter().cloned()))
        .collect();
    fn has_placeholder(ty: &Type, placeholders: &std::collections::HashSet<String>) -> bool {
        match ty {
            Type::Record(name) => {
                placeholders.contains(name)
                    || split_mangled(name).is_some_and(|(_, args)| {
                        args.iter().any(|a| has_placeholder(a, placeholders))
                    })
            }
            Type::Array(i) | Type::Map(i) | Type::Optional(i) => {
                has_placeholder(i, placeholders)
            }
            Type::Tuple(items) => items.iter().any(|i| has_placeholder(i, placeholders)),
            Type::Func(params, ret) => {
                params.iter().any(|p| has_placeholder(p, placeholders))
                    || has_placeholder(ret, placeholders)
            }
            Type::Result(ok, err) => {
                has_placeholder(ok, placeholders) || has_placeholder(err, placeholders)
            }
            _ => false,
        }
    }
    let mut added = false;
    for candidate in candidates {
        if decls.iter().any(|d| d.name == candidate) {
            continue;
        }
        let Some((base, args)) = split_mangled(&candidate) else {
            continue;
        };
        if args.iter().any(|a| has_placeholder(a, &placeholders)) {
            continue;
        }
        let Some(template) = decls
            .iter()
            .find(|d| d.name == base && !d.type_params.is_empty())
            .cloned()
        else {
            continue;
        };
        if args.len() != template.type_params.len() {
            return Err(Error::new(
                template.pos,
                "E216",
                format!(
                    "record '{base}' takes {} type argument(s), got {}",
                    template.type_params.len(),
                    args.len()
                ),
            ));
        }
        // A field naming a growing instantiation of its own
        // record (Box[T] { v: Box[[T]] }) would otherwise
        // expand forever in the caller's while loop: each
        // round adds one nesting level, so the depth bound
        // is the convergence check, with the program size
        // bound for branching growth.
        if !generic_args_converge(&args)
            || candidate.len() > GENERIC_TYPE_BYTE_LIMIT
            || decls.len() >= GENERIC_PROGRAM_LIMIT
            || program.len() >= GENERIC_PROGRAM_LIMIT
        {
            return Err(generic_convergence_error(template.pos));
        }
        let mut map: HashMap<String, Type> = template
            .type_params
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        map.insert(base.to_string(), Type::Record(candidate.clone()));
        let mut decl = template.clone();
        decl.name = candidate.clone();
        decl.type_params = Vec::new();
        decl.fields = template
            .fields
            .iter()
            .map(|(name, ty)| (name.clone(), subst_type(ty, &map)))
            .collect();
        for default in decl.defaults.iter_mut().flatten() {
            subst_expr(default, &map);
        }
        decls.push(decl);
        // Concrete method clones: Box.get -> Box[int].get. A method
        // with its own type parameters stays generic in the clone.
        let methods: Vec<Function> = program
            .iter()
            .filter(|f| {
                f.name
                    .strip_prefix(&format!("{base}."))
                    .is_some_and(|m| !m.contains('.'))
            })
            .cloned()
            .collect();
        for method in methods {
            let suffix = method.name[base.len()..].to_string();
            let mut clone = subst_function(&method, &map);
            clone.name = format!("{candidate}{suffix}");
            clone.type_params = method
                .type_params
                .iter()
                .filter(|p| !template.type_params.contains(p))
                .cloned()
                .collect();
            if !program.iter().any(|f| f.name == clone.name) {
                program.push(clone);
            }
        }
        added = true;
    }
    Ok(added)
}

fn rewrite_generic_calls(stmts: &mut [Stmt], function: &str, calls: &HashMap<(String, usize), String>) {
    fn expr(e: &mut Expr, function: &str, calls: &HashMap<(String, usize), String>) {
        let mut stack: Vec<&mut Expr> = vec![e];
        while let Some(node) = stack.pop() {
            match &mut node.kind {
                ExprKind::Call(name, _) => {
                    if let Some(mangled) = calls.get(&(function.to_string(), node.pos)) {
                        *name = mangled.clone();
                    }
                }
                ExprKind::MethodCall(_, method, _, _) => {
                    if let Some(mangled) = calls.get(&(function.to_string(), node.pos)) {
                        *method = mangled.clone();
                    }
                }
                _ => {}
            }
            expr_children_mut(node, &mut stack);
        }
    }
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::Let(_, _, e) | StmtKind::LetPattern(_, _, e) => expr(e, function, calls),
            StmtKind::Assign(target, _, e) => {
                expr(target, function, calls);
                expr(e, function, calls);
            }
            StmtKind::If(cond, yes, no) => {
                expr(cond, function, calls);
                rewrite_generic_calls(yes, function, calls);
                rewrite_generic_calls(no, function, calls);
            }
            StmtKind::IfLet(_, source, yes, no, _) => {
                expr(source, function, calls);
                rewrite_generic_calls(yes, function, calls);
                rewrite_generic_calls(no, function, calls);
            }
            StmtKind::While(cond, body) => {
                expr(cond, function, calls);
                rewrite_generic_calls(body, function, calls);
            }
            StmtKind::For(_, source, body) | StmtKind::ForPair(_, _, source, body) => {
                expr(source, function, calls);
                rewrite_generic_calls(body, function, calls);
            }
            StmtKind::Match(subject, cases, otherwise) => {
                expr(subject, function, calls);
                for (pattern, body) in cases {
                    expr(pattern, function, calls);
                    rewrite_generic_calls(body, function, calls);
                }
                rewrite_generic_calls(otherwise, function, calls);
            }
            StmtKind::Return(Some(e)) | StmtKind::Expr(e) | StmtKind::Throw(e) => {
                expr(e, function, calls)
            }
            StmtKind::TryCatch(body, _, _, catch_body, finally_body) => {
                rewrite_generic_calls(body, function, calls);
                rewrite_generic_calls(catch_body, function, calls);
                rewrite_generic_calls(finally_body, function, calls);
            }
            StmtKind::Provide(_, body) => {
                rewrite_generic_calls(body, function, calls)
            }
            _ => {}
        }
    }
}

fn unify(
    pattern: &Type,
    got: &Type,
    params: &[String],
    map: &mut HashMap<String, Type>,
    pos: usize,
) -> Result<(), Error> {
    match (pattern, got) {
        (Type::Record(name), _) if params.iter().any(|p| p == name) => {
            match map.get(name) {
                Some(existing) if existing != got => Err(Error::new(
                    pos,
                    "E211",
                    format!("type parameter {name}: expected {existing}, got {got}"),
                )),
                _ => {
                    map.insert(name.clone(), got.clone());
                    Ok(())
                }
            }
        }
        (Type::Record(p), Type::Record(g)) => {
            if let (Some((pb, pa)), Some((gb, ga))) = (split_mangled(p), split_mangled(g)) {
                if pb == gb && pa.len() == ga.len() {
                    for (p, g) in pa.iter().zip(ga.iter()) {
                        unify(p, g, params, map, pos)?;
                    }
                    return Ok(());
                }
            }
            if p == g {
                Ok(())
            } else {
                Err(Error::new(
                    pos,
                    "E211",
                    format!("argument: expected {pattern}, got {got}"),
                ))
            }
        }
        (Type::Array(p), Type::Array(g))
        | (Type::Map(p), Type::Map(g))
        | (Type::Optional(p), Type::Optional(g)) => unify(p, g, params, map, pos),
        (Type::Tuple(p), Type::Tuple(g)) if p.len() == g.len() => {
            for (p, g) in p.iter().zip(g.iter()) {
                unify(p, g, params, map, pos)?;
            }
            Ok(())
        }
        (Type::Func(pp, pr), Type::Func(gp, gr)) if pp.len() == gp.len() => {
            for (p, g) in pp.iter().zip(gp.iter()) {
                unify(p, g, params, map, pos)?;
            }
            unify(pr, gr, params, map, pos)
        }
        (Type::Result(po, pe), Type::Result(go, ge)) => {
            unify(po, go, params, map, pos)?;
            unify(pe, ge, params, map, pos)
        }
        _ if pattern == got => Ok(()),
        _ => Err(Error::new(
            pos,
            "E211",
            format!("argument: expected {pattern}, got {got}"),
        )),
    }
}

// Inheritance, interfaces, traits: expand before checking.
// - `record Dog extends Animal` inherits Animal's fields (prefix
//   layout, so a Dog value works where an Animal is expected) and
//   methods; an override must keep the parent signature.
// - `interface Speaker { fn speak() -> str }` is a structural
//   contract; `trait` adds default method bodies that implementing
//   records inherit. `implements` validates the contract at the
//   declaration; conversion to an interface value also works
//   structurally for any record with the methods.
fn expand_inheritance(
    program: &mut Vec<Function>,
    decls: &mut Vec<RecordDecl>,
) -> Result<(), Error> {
    let index: HashMap<String, usize> = decls
        .iter()
        .enumerate()
        .map(|(i, d)| (d.name.clone(), i))
        .collect();
    // Depth order so parents expand before children.
    fn depth(
        name: &str,
        decls: &[RecordDecl],
        index: &HashMap<String, usize>,
        seen: &mut Vec<String>,
    ) -> Result<usize, Error> {
        let Some(&i) = index.get(name) else { return Ok(0) };
        let decl = &decls[i];
        match &decl.parent {
            None => Ok(0),
            Some(parent) => {
                if seen.iter().any(|n| n == parent) {
                    return Err(Error::new(
                        decl.pos,
                        "E217",
                        format!("record '{name}' inheritance cycle through '{parent}'"),
                    ));
                }
                seen.push(parent.clone());
                Ok(depth(parent, decls, index, seen)? + 1)
            }
        }
    }
    let mut order: Vec<usize> = (0..decls.len()).collect();
    let mut depths = Vec::new();
    for decl in decls.iter() {
        depths.push(depth(&decl.name, decls, &index, &mut vec![decl.name.clone()])?);
    }
    order.sort_by_key(|&i| depths[i]);
    for &i in &order {
        let decl = decls[i].clone();
        if let Some(parent_name) = &decl.parent {
            let Some(&pi) = index.get(parent_name) else {
                return Err(Error::new(
                    decl.pos,
                    "E217",
                    format!("record '{}' extends unknown record '{parent_name}'", decl.name),
                ));
            };
            let parent = decls[pi].clone();
            if parent.is_interface {
                return Err(Error::new(
                    decl.pos,
                    "E217",
                    format!("record '{}' cannot extend interface '{parent_name}'", decl.name),
                ));
            }
            for (field, _) in &decl.fields {
                if parent.fields.iter().any(|(f, _)| f == field) {
                    return Err(Error::new(
                        decl.pos,
                        "E217",
                        format!(
                            "record '{}' repeats inherited field '{field}'",
                            decl.name
                        ),
                    ));
                }
            }
            // Override signature check.
            for method in &decl.methods {
                if parent.methods.iter().any(|m| m == method) {
                    let child_fn = program
                        .iter()
                        .find(|f| f.name == format!("{}.{}", decl.name, method));
                    let parent_fn = program
                        .iter()
                        .find(|f| f.name == format!("{}.{}", parent_name, method));
                    if let (Some(child_fn), Some(parent_fn)) = (child_fn, parent_fn) {
                        let child_sig: Vec<Type> =
                            child_fn.args.iter().skip(1).map(|(_, t)| t.clone()).collect();
                        let parent_sig: Vec<Type> =
                            parent_fn.args.iter().skip(1).map(|(_, t)| t.clone()).collect();
                        if child_sig != parent_sig
                            || (child_fn.ret.is_some()
                                && parent_fn.ret.is_some()
                                && child_fn.ret != parent_fn.ret)
                        {
                            return Err(Error::new(
                                child_fn.pos,
                                "E217",
                                format!(
                                    "method '{}.{}' override must keep the parent signature",
                                    decl.name, method
                                ),
                            ));
                        }
                    }
                }
            }
            let mut fields = parent.fields.clone();
            fields.extend(decl.fields.iter().cloned());
            let mut defaults = parent.defaults.clone();
            defaults.extend(decl.defaults.iter().cloned());
            let mut methods = parent.methods.clone();
            for method in &decl.methods {
                if !methods.contains(method) {
                    methods.push(method.clone());
                }
            }
            // Inherited method clones with self retyped to the child.
            for method in &parent.methods {
                if decl.methods.contains(method) {
                    continue;
                }
                if let Some(source) = program
                    .iter()
                    .find(|f| f.name == format!("{parent_name}.{method}"))
                    .cloned()
                {
                    let mut clone = source;
                    clone.name = format!("{}.{}", decl.name, method);
                    if let Some((_, ty)) = clone.args.first_mut() {
                        *ty = Type::Record(decl.name.clone());
                    }
                    if !program.iter().any(|f| f.name == clone.name) {
                        program.push(clone);
                    }
                }
            }
            decls[i].fields = fields;
            decls[i].defaults = defaults;
            decls[i].methods = methods;
        }
    }
    // Interfaces/traits: validate implements, inherit trait defaults.
    for i in 0..decls.len() {
        let decl = decls[i].clone();
        if decl.is_interface {
            continue;
        }
        for iface_name in &decl.interfaces {
            let Some(&ii) = index.get(iface_name) else {
                return Err(Error::new(
                    decl.pos,
                    "E217",
                    format!("record '{}' implements unknown interface '{iface_name}'", decl.name),
                ));
            };
            let iface = decls[ii].clone();
            if !iface.is_interface {
                return Err(Error::new(
                    decl.pos,
                    "E217",
                    format!("'{iface_name}' is a record, not an interface"),
                ));
            }
            for method in &iface.methods {
                let iface_fn = program
                    .iter()
                    .find(|f| f.name == format!("{iface_name}.{method}"))
                    .cloned();
                let impl_fn = program
                    .iter()
                    .find(|f| f.name == format!("{}.{}", decl.name, method))
                    .cloned();
                match (iface_fn, impl_fn) {
                    (Some(iface_fn), Some(impl_fn)) => {
                        let iface_sig: Vec<Type> =
                            iface_fn.args.iter().skip(1).map(|(_, t)| t.clone()).collect();
                        let impl_sig: Vec<Type> =
                            impl_fn.args.iter().skip(1).map(|(_, t)| t.clone()).collect();
                        if iface_sig != impl_sig
                            || (iface_fn.ret.is_some()
                                && impl_fn.ret.is_some()
                                && iface_fn.ret != impl_fn.ret)
                        {
                            return Err(Error::new(
                                impl_fn.pos,
                                "E217",
                                format!(
                                    "method '{}.{}' does not match interface '{iface_name}'",
                                    decl.name, method
                                ),
                            ));
                        }
                    }
                    (Some(iface_fn), None) => {
                        if iface_fn.body.is_empty() {
                            return Err(Error::new(
                                decl.pos,
                                "E217",
                                format!(
                                    "record '{}' implements '{iface_name}' but has no method '{method}'",
                                    decl.name
                                ),
                            ));
                        }
                        // Trait default method, inherited.
                        let mut clone = iface_fn;
                        clone.name = format!("{}.{}", decl.name, method);
                        if let Some((_, ty)) = clone.args.first_mut() {
                            *ty = Type::Record(decl.name.clone());
                        }
                        program.push(clone.clone());
                        if !decls[i].methods.contains(method) {
                            decls[i].methods.push(method.clone());
                        }
                        // Descendants inherit the default too
                        // (inheritance expansion already ran).
                        let descendants: Vec<String> = decls
                            .iter()
                            .filter(|d| {
                                let mut current = d.parent.clone();
                                while let Some(parent) = current {
                                    if parent == decl.name {
                                        return true;
                                    }
                                    current = decls
                                        .iter()
                                        .find(|x| x.name == parent)
                                        .and_then(|x| x.parent.clone());
                                }
                                false
                            })
                            .map(|d| d.name.clone())
                            .collect();
                        for descendant in descendants {
                            if program
                                .iter()
                                .any(|f| f.name == format!("{descendant}.{method}"))
                            {
                                continue;
                            }
                            let mut child_clone = clone.clone();
                            child_clone.name = format!("{descendant}.{method}");
                            if let Some((_, ty)) = child_clone.args.first_mut() {
                                *ty = Type::Record(descendant.clone());
                            }
                            program.push(child_clone);
                            if let Some(d) =
                                decls.iter_mut().find(|d| d.name == descendant)
                            {
                                if !d.methods.contains(method) {
                                    d.methods.push(method.clone());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn ffi_type(ty: &Type, records: &HashMap<&str, &RecordDecl>) -> bool {
    ffi_type_inner(ty, records, true, &mut Vec::new())
}

// A type that can cross the FFI boundary by value: a scalar, a
// record whose fields can all cross, or -- only as a direct
// extern parameter -- a callback whose parameters and result
// can cross. A fn inside a record field or nested inside a
// callback has no closure slot to capture through, and a
// recursive record has no finite C struct; both are rejected
// here instead of reaching the emitter.
fn ffi_type_inner(
    ty: &Type,
    records: &HashMap<&str, &RecordDecl>,
    allow_callback: bool,
    seen: &mut Vec<String>,
) -> bool {
    match ty {
        Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr(_) => true,
        Type::Record(name) => {
            if seen.contains(name) {
                return false;
            }
            let Some(decl) = records.get(name.as_str()) else {
                return false;
            };
            if decl.is_interface {
                return false;
            }
            seen.push(name.clone());
            let ok = decl
                .fields
                .iter()
                .all(|(_, field)| ffi_type_inner(field, records, false, seen));
            seen.pop();
            ok
        }
        Type::Func(params, ret) => {
            allow_callback
                && params
                    .iter()
                    .all(|param| ffi_type_inner(param, records, false, seen))
                && (**ret == Type::Void
                    || ffi_type_inner(ret, records, false, seen))
        }
        _ => false,
    }
}

/// Effects inferred from each function body, transitively:
/// direct strict-table builtin effects, extern calls (native
/// code is `process`), and the declared-plus-inferred effects
/// of every called or referenced function, minus whatever an
/// enclosing `provide` block satisfies at that site. Method
/// calls resolve to `self`'s record when the receiver is
/// `self`, otherwise to every method of that name (the walk
/// has no types; the body checker charges the exact method at
/// the call site, this map only carries effects across calls).
/// A lambda's effects land on the function that references it,
/// which is where they are charged. Fixpoint over the call
/// graph, so recursion and mutual recursion converge.
fn inferred_effects(
    program: &[Function],
    ids: &HashMap<&str, usize>,
    externs: &HashMap<&str, &ExternDecl>,
) -> HashMap<String, Vec<String>> {
    // Per function: direct (effect, provided-at-site) pairs and
    // (callee, provided-at-site) edges.
    type Site = Vec<String>;
    let mut direct: HashMap<String, Vec<(String, Site)>> = HashMap::new();
    let mut edges: HashMap<String, Vec<(String, Site)>> = HashMap::new();
    // Bound names at each site: parameters, lets, loop and
    // pattern bindings, and comprehension/reduce variables.
    // A call or reference to a bound name is the local value,
    // never the builtin or declared function it shadows, so
    // it records no direct effect and no call edge. A lambda
    // body starts from its parameters plus the names bound
    // at its reference site (its captures); reference sites
    // are collected while walking, so the walk repeats until
    // those sets stop growing (a lambda inside a lambda).
    type Bound = Vec<String>;
    fn walk_expr(
        e: &Expr,
        current: &str,
        provided: &Site,
        bound: &Bound,
        program: &[Function],
        ids: &HashMap<&str, usize>,
        externs: &HashMap<&str, &ExternDecl>,
        direct: &mut Vec<(String, Site)>,
        edges: &mut Vec<(String, Site)>,
        lambda_bound: &mut HashMap<String, Bound>,
    ) {
        let walk = |e: &Expr,
                        bound: &Bound,
                        direct: &mut Vec<(String, Site)>,
                        edges: &mut Vec<(String, Site)>,
                        lambda_bound: &mut HashMap<String, Bound>| {
            walk_expr(
                e, current, provided, bound, program, ids, externs,
                direct, edges, lambda_bound,
            );
        };
        match &e.kind {
            ExprKind::Call(name, args) => {
                if !bound.iter().any(|b| b == name) {
                    let base = split_mangled(name)
                        .map(|(b, _)| b)
                        .unwrap_or(name.as_str());
                    if ids.contains_key(base) {
                        edges.push((base.to_string(), provided.clone()));
                    } else if externs.contains_key(name.as_str()) {
                        direct.push(("process".to_string(), provided.clone()));
                    } else if let Some(effect) =
                        builtin_effect_strict(name)
                    {
                        direct.push((effect.to_string(), provided.clone()));
                    }
                }
                for arg in args {
                    walk(arg, bound, direct, edges, lambda_bound);
                }
            }
            ExprKind::MethodCall(object, method, args, _) => {
                let mut targets: Vec<String> = Vec::new();
                if let ExprKind::Var(name) = &object.kind {
                    if name == "self" {
                        if let Some((record, _)) =
                            current.rsplit_once('.')
                        {
                            let full = format!("{record}.{method}");
                            if ids.contains_key(full.as_str()) {
                                targets.push(full);
                            }
                        }
                    }
                }
                if targets.is_empty() {
                    for f in program {
                        if f.name
                            .rsplit_once('.')
                            .is_some_and(|(_, m)| m == method)
                        {
                            targets.push(f.name.clone());
                        }
                    }
                }
                for target in targets {
                    edges.push((target, provided.clone()));
                }
                walk(object, bound, direct, edges, lambda_bound);
                for arg in args {
                    walk(arg, bound, direct, edges, lambda_bound);
                }
            }
            ExprKind::Var(name) => {
                if name.starts_with("__lambda_") {
                    let entry =
                        lambda_bound.entry(name.clone()).or_default();
                    for b in bound {
                        if !entry.contains(b) {
                            entry.push(b.clone());
                        }
                    }
                }
                if !bound.iter().any(|b| b == name)
                    && ids.contains_key(name.as_str())
                {
                    edges.push((name.clone(), provided.clone()));
                }
            }
            ExprKind::Comprehension(projection, name, source, filter) => {
                walk(source, bound, direct, edges, lambda_bound);
                let mut inner = bound.clone();
                inner.push(name.clone());
                walk(projection, &inner, direct, edges, lambda_bound);
                if let Some(filter) = filter {
                    walk(filter, &inner, direct, edges, lambda_bound);
                }
            }
            ExprKind::Reduce(_, projection, name, source, predicate) => {
                walk(source, bound, direct, edges, lambda_bound);
                let mut inner = bound.clone();
                inner.push(name.clone());
                walk(projection, &inner, direct, edges, lambda_bound);
                if let Some(predicate) = predicate {
                    walk(predicate, &inner, direct, edges, lambda_bound);
                }
            }
            ExprKind::Array(items)
            | ExprKind::Tuple(items)
            | ExprKind::Template(items) => {
                for item in items {
                    walk(item, bound, direct, edges, lambda_bound);
                }
            }
            ExprKind::Record(_, fields) => {
                for (_, value) in fields {
                    walk(value, bound, direct, edges, lambda_bound);
                }
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    walk(key, bound, direct, edges, lambda_bound);
                    walk(value, bound, direct, edges, lambda_bound);
                }
            }
            ExprKind::Index(base, index)
            | ExprKind::Binary(_, base, index) => {
                walk(base, bound, direct, edges, lambda_bound);
                walk(index, bound, direct, edges, lambda_bound);
            }
            ExprKind::Choose(cond, yes, no) => {
                walk(cond, bound, direct, edges, lambda_bound);
                walk(yes, bound, direct, edges, lambda_bound);
                walk(no, bound, direct, edges, lambda_bound);
            }
            ExprKind::CallExpr(callee, args) => {
                walk(callee, bound, direct, edges, lambda_bound);
                for arg in args {
                    walk(arg, bound, direct, edges, lambda_bound);
                }
            }
            ExprKind::Slice(base, lo, hi) => {
                walk(base, bound, direct, edges, lambda_bound);
                if let Some(lo) = lo {
                    walk(lo, bound, direct, edges, lambda_bound);
                }
                if let Some(hi) = hi {
                    walk(hi, bound, direct, edges, lambda_bound);
                }
            }
            ExprKind::Field(base, _)
            | ExprKind::OptField(base, _)
            | ExprKind::Await(base)
            | ExprKind::Move(base)
            | ExprKind::Borrow(base)
            | ExprKind::Spread(base)
            | ExprKind::Try(base)
            | ExprKind::Unary(_, base) => {
                walk(base, bound, direct, edges, lambda_bound);
            }
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::NoneLit => {}
        }
    }
    fn walk_stmts(
        stmts: &[Stmt],
        current: &str,
        provided: &Site,
        bound: &Bound,
        program: &[Function],
        ids: &HashMap<&str, usize>,
        externs: &HashMap<&str, &ExternDecl>,
        direct: &mut Vec<(String, Site)>,
        edges: &mut Vec<(String, Site)>,
        lambda_bound: &mut HashMap<String, Bound>,
    ) {
        let mut bound = bound.clone();
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Let(name, _, e) => {
                    walk_expr(e, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    bound.push(name.clone());
                }
                StmtKind::LetPattern(names, _, e) => {
                    walk_expr(e, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    bound.extend(names.iter().cloned());
                }
                StmtKind::Expr(e) | StmtKind::Throw(e) => {
                    walk_expr(e, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::Assign(target, _, e) => {
                    walk_expr(target, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    walk_expr(e, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::If(cond, yes, no) => {
                    walk_expr(cond, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    walk_stmts(yes, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    walk_stmts(no, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::While(cond, body) => {
                    walk_expr(cond, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    walk_stmts(body, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::For(name, source, body) => {
                    walk_expr(source, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    let mut inner = bound.clone();
                    inner.push(name.clone());
                    walk_stmts(body, current, provided, &inner, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::ForPair(first, second, source, body) => {
                    walk_expr(source, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    let mut inner = bound.clone();
                    inner.push(first.clone());
                    inner.push(second.clone());
                    walk_stmts(body, current, provided, &inner, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::Match(subject, cases, otherwise) => {
                    walk_expr(subject, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    for (pattern, body) in cases {
                        let mut inner = bound.clone();
                        if let Some((_, name, _)) =
                            match_binding(pattern)
                        {
                            inner.push(name.to_string());
                        } else {
                            walk_expr(pattern, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                        }
                        walk_stmts(body, current, provided, &inner, program, ids, externs, direct, edges, lambda_bound);
                    }
                    walk_stmts(otherwise, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::IfLet(name, source, yes, no, _) => {
                    walk_expr(source, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    let mut inner = bound.clone();
                    inner.push(name.clone());
                    walk_stmts(yes, current, provided, &inner, program, ids, externs, direct, edges, lambda_bound);
                    walk_stmts(no, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::Return(e) => {
                    if let Some(e) = e {
                        walk_expr(e, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    }
                }
                StmtKind::TryCatch(body, name, _, catch, finally) => {
                    walk_stmts(body, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                    let mut inner = bound.clone();
                    inner.push(name.clone());
                    walk_stmts(catch, current, provided, &inner, program, ids, externs, direct, edges, lambda_bound);
                    walk_stmts(finally, current, provided, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::Provide(effects, body) => {
                    let mut inner = provided.clone();
                    for effect in effects {
                        inner.push(normalize_effect(effect).to_string());
                    }
                    walk_stmts(body, current, &inner, &bound, program, ids, externs, direct, edges, lambda_bound);
                }
                StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }
    let mut lambda_bound: HashMap<String, Bound> = HashMap::new();
    loop {
        let before: usize =
            lambda_bound.values().map(|b| b.len()).sum();
        for f in program {
            let mut d = Vec::new();
            let mut e = Vec::new();
            let mut bound: Bound =
                f.args.iter().map(|(name, _)| name.clone()).collect();
            if let Some(captures) = lambda_bound.get(&f.name) {
                for name in captures {
                    if !bound.contains(name) {
                        bound.push(name.clone());
                    }
                }
            }
            walk_stmts(&f.body, &f.name, &Vec::new(), &bound, program, ids, externs, &mut d, &mut e, &mut lambda_bound);
            direct.insert(f.name.clone(), d);
            edges.insert(f.name.clone(), e);
        }
        let after: usize =
            lambda_bound.values().map(|b| b.len()).sum();
        if after == before {
            break;
        }
    }
    let mut inferred: HashMap<String, Vec<String>> = HashMap::new();
    loop {
        let mut changed = false;
        for f in program {
            let mut set: Vec<String> = Vec::new();
            let add = |effect: &str, provided: &Site, set: &mut Vec<String>| {
                if !provided.iter().any(|p| p == effect)
                    && !set.iter().any(|e| e == effect)
                {
                    set.push(effect.to_string());
                }
            };
            for (effect, provided) in &direct[&f.name] {
                add(effect, provided, &mut set);
            }
            for (callee, provided) in &edges[&f.name] {
                if let Some(&index) = ids.get(callee.as_str()) {
                    for effect in declared_effects(&program[index]) {
                        add(&effect, provided, &mut set);
                    }
                }
                if let Some(effects) = inferred.get(callee) {
                    for effect in effects.clone() {
                        add(&effect, provided, &mut set);
                    }
                }
            }
            set.sort_by_key(|e| EFFECTS.iter().position(|x| x == e).unwrap_or(EFFECTS.len()));
            if inferred.get(&f.name) != Some(&set) {
                inferred.insert(f.name.clone(), set);
                changed = true;
            }
        }
        if !changed {
            return inferred;
        }
    }
}

/// Strict declaration shape: known effects only, each once,
/// `pure` alone. Checked for every function up front so a
/// generic template is judged even before instantiation.
fn validate_needs(f: &Function) -> Result<(), Error> {
    let mut seen: Vec<&str> = Vec::new();
    for name in &f.needs {
        let effect = normalize_effect(name);
        if effect != "pure" && !EFFECTS.contains(&effect) {
            return Err(Error::new(
                f.pos,
                "E233",
                format!(
                    "'{}' declares unknown effect '{name}' in needs; known effects: fs, net, clock, env, process, random, io, pure",
                    f.name
                ),
            ));
        }
        if seen.contains(&effect) {
            return Err(Error::new(
                f.pos,
                "E233",
                format!("'{}' declares needs '{effect}' twice; declare each effect once", f.name),
            ));
        }
        seen.push(effect);
    }
    if seen.contains(&"pure") && seen.len() > 1 {
        return Err(Error::new(
            f.pos,
            "E233",
            format!("'{}' declares needs 'pure' with other effects; pure must stand alone", f.name),
        ));
    }
    Ok(())
}

fn check_once(
    program: &[Function],
    decls: &[RecordDecl],
    enum_decls: &[EnumDecl],
    const_decls: &[ConstDecl],
    extern_decls: &[ExternDecl],
    options: &CheckOptions,
) -> Result<Types, Error> {
    let mut ids = HashMap::new();
    // Built-in records for JSON/date/test helpers, unless the program
    // declares its own with the same name.
    let mut owned_decls: Vec<RecordDecl> = decls.to_vec();
    let field = |name: &str, ty: Type| (name.to_string(), ty);
    if !owned_decls.iter().any(|d| d.name == "Json") {
        owned_decls.push(RecordDecl {
            name: "Json".into(), type_params: Vec::new(),
            fields: vec![
                field("kind", Type::Int), field("b", Type::Bool), field("i", Type::Int),
                field("f", Type::Float), field("s", Type::Str),
                field("arr", Type::Array(Box::new(Type::Record("Json".into())))),
                field("obj", Type::Map(Box::new(Type::Record("Json".into())))),
            ],
            defaults: vec![None; 7],
            methods: Vec::new(), parent: None, interfaces: Vec::new(), is_interface: false, is_trait: false,
            pos: 0,
        });
    }
    if !owned_decls.iter().any(|d| d.name == "DateTime") {
        owned_decls.push(RecordDecl {
            name: "DateTime".into(), type_params: Vec::new(),
            fields: ["year", "month", "day", "hour", "minute", "second", "weekday", "yearday"]
                .iter().map(|n| field(n, Type::Int)).collect(),
            defaults: vec![None; 8],
            methods: Vec::new(), parent: None, interfaces: Vec::new(), is_interface: false, is_trait: false,
            pos: 0,
        });
    }
    if !owned_decls.iter().any(|d| d.name == "TestCtx") {
        owned_decls.push(RecordDecl {
            name: "TestCtx".into(), type_params: Vec::new(),
            fields: vec![field("passed", Type::Int), field("failed", Type::Int)],
            defaults: vec![None; 2],
            methods: Vec::new(), parent: None, interfaces: Vec::new(), is_interface: false, is_trait: false,
            pos: 0,
        });
    }
    for name in ["Future", "Channel"] {
        if !owned_decls.iter().any(|d| d.name == name) {
            owned_decls.push(RecordDecl {
                name: name.into(),
                type_params: vec!["T".into()],
                fields: Vec::new(),
                defaults: Vec::new(),
                methods: Vec::new(),
                parent: None,
                interfaces: Vec::new(),
                is_interface: false,
                is_trait: false,
                pos: 0,
            });
        }
    }
    let decls: &[RecordDecl] = &owned_decls;
    let mut types = Types {
        records: decls.to_vec(),
        enums: enum_decls.to_vec(),
        externs: extern_decls.to_vec(),
        ..Types::default()
    };
    // Register every record first so fields may refer to records declared
    // later, to each other, and (through arrays/maps) to themselves.
    let mut records: HashMap<&str, &RecordDecl> = HashMap::new();
    for decl in decls {
        if builtin(&decl.name)
            || matches!(decl.name.as_str(), "int" | "float" | "bool" | "str" | "bytes" | "void" | "main" | "record")
            || records.insert(decl.name.as_str(), decl).is_some()
        {
            return Err(Error::new(
                decl.pos,
                "E216",
                format!("record '{}' already exists or is reserved", decl.name),
            ));
        }
    }
    let mut enums: HashMap<&str, &EnumDecl> = HashMap::new();
    for decl in enum_decls {
        if builtin(&decl.name)
            || matches!(decl.name.as_str(), "int" | "float" | "bool" | "str" | "bytes" | "void" | "main" | "record" | "enum")
            || records.contains_key(decl.name.as_str())
            || enums.insert(decl.name.as_str(), decl).is_some()
        {
            return Err(Error::new(decl.pos, "E216", format!("enum '{}' already exists or is reserved", decl.name)));
        }
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for variant in &decl.variants {
            if seen.contains(&variant.as_str()) {
                return Err(Error::new(decl.pos, "E216", format!("enum '{}' repeats variant '{variant}'", decl.name)));
            }
            seen.insert(variant);
        }
    }
    for decl in decls {
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (field, ty) in &decl.fields {
            if seen.contains(&field.as_str()) {
                return Err(Error::new(
                    decl.pos,
                    "E217",
                    format!("record '{}' repeats field '{field}'", decl.name),
                ));
            }
            seen.insert(field);
            if *ty == Type::Void {
                return Err(Error::new(
                    decl.pos,
                    "E203",
                    format!("field '{field}' cannot be void"),
                ));
            }
            validate_type_params(ty, decl.pos, &records, &enums, &decl.type_params)?;
        }
    }
    // Register consts before functions so bodies can use them and name
    // collisions are reported at the declaration.
    let mut const_map: HashMap<&str, &ConstDecl> = HashMap::new();
    for decl in const_decls {
        if builtin(&decl.name)
            || matches!(decl.name.as_str(), "int" | "float" | "bool" | "str" | "bytes" | "void" | "main" | "record" | "const")
            || records.contains_key(decl.name.as_str())
            || enums.contains_key(decl.name.as_str())
            || const_map.insert(decl.name.as_str(), decl).is_some()
        {
            return Err(Error::new(
                decl.pos,
                "E219",
                format!("const '{}' already exists or is reserved", decl.name),
            ));
        }
    }
    for decl in const_decls {
        const_value(decl, &const_map, &mut types.consts)?;
    }
    // Extern (FFI) declarations: a closed subset of C signatures.
    // int crosses as a C int return / 64-bit register argument,
    // float as double, bool as int, str as a NUL-terminated copy
    // (const char * in, copied const char * out, NULL -> "").
    let mut externs: HashMap<&str, &ExternDecl> = HashMap::new();
    for decl in extern_decls {
        let bad_name = (builtin(&decl.name) && !matches!(decl.name.as_str(),
                "sqrt" | "pow" | "floor" | "ceil" | "round" | "trunc" | "log" | "exp" | "sin"
                | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "abs"))
            || matches!(
                decl.name.as_str(),
                "int" | "float" | "bool" | "str" | "bytes" | "void" | "main" | "record"
                    | "const" | "extern"
            )
            || decl.name.starts_with("gc_")
            || decl.name.starts_with("gw_")
            || records.contains_key(decl.name.as_str())
            || enums.contains_key(decl.name.as_str())
            || types.consts.contains_key(&decl.name)
            || externs.insert(decl.name.as_str(), decl).is_some();
        if bad_name {
            return Err(Error::new(
                decl.pos,
                "E220",
                format!("extern '{}' already exists or is reserved", decl.name),
            ));
        }
        if let Some(lib) = &decl.lib {
            let ok = !lib.is_empty()
                && lib.len() <= 64
                && lib
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.'))
                && !lib.starts_with('.');
            if !ok {
                return Err(Error::new(
                    decl.pos,
                    "E220",
                    format!("extern library '{lib}' must be a plain name like \"m\" or \"SDL2\""),
                ));
            }
        }
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (index, (name, ty)) in decl.args.iter().enumerate() {
            if decl.variadic && index + 1 == decl.args.len() {
                continue;
            }
            if name != "_" && seen.contains(&name.as_str()) {
                return Err(Error::new(
                    decl.pos,
                    "E220",
                    format!("extern '{}' repeats parameter '{name}'", decl.name),
                ));
            }
            seen.insert(name);
            if !ffi_type(ty, &records) {
                return Err(Error::new(
                    decl.pos,
                    "E220",
                    format!(
                        "extern '{}' parameter '{name}': FFI supports int, float, bool, str, ptr, record structs, and fn callbacks, got {ty}",
                        decl.name
                    ),
                ));
            }
        }
        if !(decl.ret == Type::Void
            || (!matches!(decl.ret, Type::Func(..))
                && ffi_type(&decl.ret, &records)))
        {
            return Err(Error::new(
                decl.pos,
                "E220",
                format!(
                    "extern '{}' return: FFI supports int, float, bool, str, ptr, record structs, void, got {}",
                    decl.name, decl.ret
                ),
            ));
        }
    }
    for (i, f) in program.iter().enumerate() {
        if core_builtin(&f.name)
            || f.name == "record"
            || records.contains_key(f.name.as_str())
            || enums.contains_key(f.name.as_str())
            || types.consts.contains_key(&f.name)
            || externs.contains_key(f.name.as_str())
            || ids.insert(f.name.as_str(), i).is_some()
        {
            return Err(Error::new(
                f.pos,
                "E202",
                format!("function '{}' already exists", f.name),
            ));
        }
        if f.name == "main" && (!f.args.is_empty() || !matches!(f.ret, None | Some(Type::Void))) {
            return Err(Error::new(
                f.pos,
                "E201",
                "main must take no arguments and return void",
            ));
        }
        let mut signature = Vec::new();
        let mut seen_default = false;
        for (index, (name, ty)) in f.args.iter().enumerate() {
            if *ty == Type::Void {
                return Err(Error::new(f.pos, "E203", format!("parameter '{name}' cannot be void")));
            }
            signature.push(validate_type_params(ty, f.pos, &records, &enums, &f.type_params)?);
            let has_default = f.defaults.get(index).is_some_and(|d| d.is_some());
            if has_default { seen_default = true; }
            if seen_default && !has_default && !(f.variadic && index + 1 == f.args.len()) {
                return Err(Error::new(f.pos, "E203", format!("parameter '{name}' without a default cannot follow a default parameter")));
            }
        }
        types.signatures.insert(f.name.clone(), signature);
        if !f.type_params.is_empty() && f.ret.is_none() {
            return Err(Error::new(
                f.pos,
                "E208",
                format!("generic function '{}' needs an explicit return type", f.name),
            ));
        }
        if let Some(ty) = &f.ret {
            let ty = validate_type_params(ty, f.pos, &records, &enums, &f.type_params)?;
            types.ret.insert(f.name.clone(), ty);
        }
    }
    if !ids.contains_key("main") {
        return Err(Error::new(0, "E200", "missing main function"));
    }

    let summaries = compute_summaries(program, &ids, &records);
    let consts = types.consts.clone();
    // Signatures never change during body checking; cloning the whole
    // map per function made checking quadratic in program size.
    let signatures = types.signatures.clone();
    if options.strict_effects {
        for f in program {
            if !options.exempt_fns.contains(&f.name)
                && !f.name.starts_with("__lambda_")
            {
                validate_needs(f)?;
            }
        }
    }
    let inferred = if options.strict_effects {
        inferred_effects(program, &ids, &externs)
    } else {
        HashMap::new()
    };
    let ctx = CheckCtx {
        program,
        ids: &ids,
        records: &records,
        enums: &enums,
        signatures: &signatures,
        consts: &consts,
        externs: &externs,
        options,
        inferred: &inferred,
        summaries: &summaries,
    };
    for i in call_order(program, &ids)? {
        // Lambdas are checked at their definition site, where the
        // enclosing scope (and therefore capture types) is known.
        if program[i].name.starts_with("__lambda_") || !program[i].type_params.is_empty() {
            continue;
        }
        check_one(&ctx, &mut types, i)?;
    }
    for i in 0..program.len() {
        check_one(&ctx, &mut types, i)?;
    }
    // Whole-body data-race pass (enclosing-thread writes
    // while a spawn/async reader may run, stored handlers,
    // use after channel send). After body checking so the
    // program is otherwise valid and captures are known.
    race_body_check(
        program,
        &ids,
        &records,
        &summaries,
        &types.captures,
        &types.closure_env,
        &options.exempt_fns,
    )?;
    // Strict effects: a declared effect the body never uses,
    // directly or through a call, is an error. Missing effects
    // were already rejected at their use site.
    for (name, pos, declared, used) in &types.strict_reports {
        for effect in declared {
            if !used.contains(effect) {
                return Err(Error::new(
                    *pos,
                    "E233",
                    format!(
                        "'{name}' declares needs '{effect}' but never uses it; remove '{effect}' from the needs declaration"
                    ),
                ));
            }
        }
    }
    Ok(types)
}


struct CheckCtx<'a, 'b> {
    program: &'a [Function],
    ids: &'b HashMap<&'a str, usize>,
    records: &'b HashMap<&'a str, &'a RecordDecl>,
    enums: &'b HashMap<&'a str, &'a EnumDecl>,
    signatures: &'b HashMap<String, Vec<Type>>,
    consts: &'b HashMap<String, ConstValue>,
    externs: &'b HashMap<&'a str, &'a ExternDecl>,
    options: &'b CheckOptions,
    inferred: &'b HashMap<String, Vec<String>>,
    summaries: &'b HashMap<String, FnSummary>,
}

fn check_one(ctx: &CheckCtx, types: &mut Types, i: usize) -> Result<(), Error> {
    let f = &ctx.program[i];
    if !f.type_params.is_empty() {
        return Ok(());
    }
    // Interface/trait signature without a body: nothing to check.
    if f.body.is_empty() {
        if let Some((base, _)) = f.name.rsplit_once('.') {
            if ctx.records.get(base).is_some_and(|d| d.is_interface) {
                types.ret.entry(f.name.clone()).or_insert(Type::Void);
                return Ok(());
            }
        }
    }
    if !types.checked_fns.insert(f.name.clone()) {
        return Ok(());
    }
    let known_ret = types.ret.get(&f.name).cloned();
    let closure_vars = types
        .closure_env
        .get(&f.name)
        .cloned()
        .unwrap_or_default();
    let mut body = Body {
        program: ctx.program,
        ids: ctx.ids,
        records: ctx.records,
        enums: ctx.enums,
        signatures: ctx.signatures,
        consts: ctx.consts,
        externs: ctx.externs,
        types,
        locals: HashMap::new(),
        loop_depth: 0,
        ret: if f.name == "main" {
            Some(Type::Void)
        } else {
            known_ret
        },
        current_fn: &f.name,
        declared: declared_effects(f),
        has_declared: !f.needs.is_empty(),
        strict: ctx.options.strict_effects,
        options: ctx.options,
        // Library (std:) bodies and lambdas carry no needs
        // declaration of their own: callers and the referencing
        // function are charged their inferred effects instead.
        exempt: ctx.options.exempt_fns.contains(&f.name)
            || f.name.starts_with("__lambda_"),
        inferred: ctx.inferred,
        used_effects: Vec::new(),
        provided: Vec::new(),
        moved: std::collections::HashSet::new(),
        maybe_moved: std::collections::HashSet::new(),
        aliases: Vec::new(),
        break_stack: Vec::new(),
        continue_stack: Vec::new(),
        throw_stack: Vec::new(),
        closure_vars,
        summaries: ctx.summaries,
        chain_types: HashMap::new(),
        chain_level: false,
    };
    // Defaults: literal/const only (checked with no locals in scope).
    for (index, default) in f.defaults.iter().enumerate() {
        if let Some(default) = default {
            let want = ctx.signatures[&f.name][index].clone();
            body.check_default(default, &want)?;
        }
    }
    // Closure captures bind like parameters, before them.
    if let Some(captures) = body.types.captures.get(&f.name).cloned() {
        for (name, ty) in captures {
            body.locals.insert(name, ty);
        }
    }
    for ((name, _), ty) in f.args.iter().zip(&ctx.signatures[&f.name]) {
        body.bind(name, ty.clone(), f.pos)?;
    }
    let returns = body.block(&f.body)?;
    let ret = body.ret.unwrap_or(Type::Void);
    if ret != Type::Void && !returns {
        return Err(Error::new(
            f.pos,
            "E209",
            format!("'{}' must return {ret} on every path", f.name),
        ));
    }
    if body.strict && !body.exempt {
        let report = (
            f.name.clone(),
            f.pos,
            body.declared.clone(),
            body.used_effects.clone(),
        );
        body.types.strict_reports.push(report);
    }
    body.types.ret.insert(f.name.clone(), ret);
    Ok(())
}


// Free variable names of a lambda body, in first-use order: names read
// or assigned that are not bound inside the lambda. Scope tracking
// mirrors the checker (no shadowing, locals expire at block end).
fn free_vars(f: &Function, program: &[Function], ids: &HashMap<&str, usize>) -> Vec<String> {
    fn expr(e: &Expr, bound: &mut Vec<String>, out: &mut Vec<String>, program: &[Function], ids: &HashMap<&str, usize>) {
        // Explicit stack: a lambda body can hold a long flat
        // chain. Comprehension scope is an action on the stack:
        // source first, then the bound name over proj/pred.
        enum Act<'a> {
            Expr(&'a Expr),
            Bind(&'a str),
            Unbind,
        }
        let mut stack = vec![Act::Expr(e)];
        while let Some(act) = stack.pop() {
            match act {
                Act::Bind(name) => bound.push(name.to_string()),
                Act::Unbind => {
                    bound.pop();
                }
                Act::Expr(node) => match &node.kind {
                    ExprKind::Var(name) => {
                        if name.starts_with("__lambda_") {
                            if let Some(&index) = ids.get(name.as_str()) {
                                for free in free_vars(&program[index], program, ids) {
                                    if !bound.iter().any(|b| b == &free)
                                        && !out.iter().any(|b| b == &free)
                                    {
                                        out.push(free);
                                    }
                                }
                            }
                        } else if !bound.iter().any(|b| b == name)
                            && !out.iter().any(|b| b == name)
                        {
                            out.push(name.clone());
                        }
                    }
                    ExprKind::Call(name, args) => {
                        if !bound.iter().any(|b| b == name)
                            && !out.iter().any(|b| b == name)
                        {
                            out.push(name.clone());
                        }
                        stack.extend(args.iter().rev().map(Act::Expr));
                    }
                    ExprKind::Comprehension(proj, name, source, pred)
                    | ExprKind::Reduce(_, proj, name, source, pred) => {
                        stack.push(Act::Unbind);
                        if let Some(pred) = pred {
                            stack.push(Act::Expr(pred));
                        }
                        stack.push(Act::Expr(proj));
                        stack.push(Act::Bind(name));
                        stack.push(Act::Expr(source));
                    }
                    _ => {
                        let mut kids = Vec::new();
                        expr_children(node, &mut kids);
                        stack.extend(kids.into_iter().rev().map(Act::Expr));
                    }
                },
            }
        }
    }
    fn block(stmts: &[Stmt], bound: &mut Vec<String>, out: &mut Vec<String>, program: &[Function], ids: &HashMap<&str, usize>) {
        let mark = bound.len();
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Let(name, _, e) => {
                    expr(e, bound, out, program, ids);
                    bound.push(name.clone());
                }
                StmtKind::LetPattern(names, _, e) => {
                    expr(e, bound, out, program, ids);
                    bound.extend(names.iter().cloned());
                }
                StmtKind::Assign(target, _, e) => {
                    expr(target, bound, out, program, ids);
                    expr(e, bound, out, program, ids);
                }
                StmtKind::If(cond, yes, no) => {
                    expr(cond, bound, out, program, ids);
                    block(yes, bound, out, program, ids);
                    block(no, bound, out, program, ids);
                }
                StmtKind::IfLet(name, source, yes, no, _) => {
                    expr(source, bound, out, program, ids);
                    bound.push(name.clone());
                    block(yes, bound, out, program, ids);
                    bound.pop();
                    block(no, bound, out, program, ids);
                }
                StmtKind::While(cond, body) => {
                    expr(cond, bound, out, program, ids);
                    block(body, bound, out, program, ids);
                }
                StmtKind::For(name, source, body) => {
                    expr(source, bound, out, program, ids);
                    bound.push(name.clone());
                    block(body, bound, out, program, ids);
                    bound.pop();
                }
                StmtKind::ForPair(first, second, source, body) => {
                    expr(source, bound, out, program, ids);
                    bound.push(first.clone());
                    bound.push(second.clone());
                    block(body, bound, out, program, ids);
                    bound.pop();
                    bound.pop();
                }
                StmtKind::Match(subject, cases, otherwise) => {
                    expr(subject, bound, out, program, ids);
                    for (pattern, body) in cases {
                        if let Some((_, name, _)) = match_binding(pattern) {
                            bound.push(name.to_string());
                            block(body, bound, out, program, ids);
                            bound.pop();
                        } else {
                            expr(pattern, bound, out, program, ids);
                            block(body, bound, out, program, ids);
                        }
                    }
                    block(otherwise, bound, out, program, ids);
                }
                StmtKind::Return(Some(e)) | StmtKind::Expr(e) | StmtKind::Throw(e) => {
                    expr(e, bound, out, program, ids)
                }
                StmtKind::TryCatch(body, name, _, catch_body, finally_body) => {
                    block(body, bound, out, program, ids);
                    bound.push(name.clone());
                    block(catch_body, bound, out, program, ids);
                    bound.pop();
                    block(finally_body, bound, out, program, ids);
                }
                StmtKind::Provide(_, body) => {
                    block(body, bound, out, program, ids)
                }
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            }
        }
        bound.truncate(mark);
    }
    let mut bound: Vec<String> = f.args.iter().map(|(name, _)| name.clone()).collect();
    let mut out = Vec::new();
    block(&f.body, &mut bound, &mut out, program, ids);
    out
}


// ---- Compile-time data-race prevention for spawn/async ----
//
// A spawn closure captures enclosing locals by reference, so a
// write to a captured variable inside the closure races with
// every other thread that can reach the same variable. The
// checker rejects such writes (E233): assignment or compound
// assignment to a captured variable, field/map writes rooted at
// one, writes through a local alias of one, and calls that may
// write one (a user function or method whose summary says it
// mutates that parameter, a mutating builtin, or a captured
// function value whose body writes it). Reading a capture,
// sending through a channel, awaiting a future, and writing
// locals created inside the closure stay legal; the safe way to
// share a result is a channel or the closure return value.
//
// The same summaries guard async functions: calling an async
// function with a local variable it writes races with the
// caller, so that is rejected too. A spawn argument whose
// captures cannot be checked (a function value of unknown
// origin) is rejected instead of trusted.
//
// Three residual holes are closed by a whole-body pass
// (RaceMode::Body, run after ordinary body checking) plus
// path-keyed closure bindings in this walk:
// 1. The enclosing thread writing a variable while a spawn
//    closure (or async function) that captured/received it
//    may still be reading it. Captures are marked live at
//    the spawn/async site and stay live until the future
//    that holds them is awaited; writing a live variable,
//    a field/map entry of it, an alias of it, or passing it
//    to a callee that writes it is rejected. Reading it on
//    the enclosing thread stays legal.
// 2. A handler closure stored in a record field, array, map
//    or tuple (or registered with an HTTP router) and later
//    called or spawned. Closure bindings are tracked by
//    path ("jobs.*", "h.cb"), so a stored handler is walked
//    like a plain closure variable; an unknown stored
//    handler called inside spawn is rejected like an
//    unknown closure variable.
// 3. A record (or other shareable value) sent through a
//    channel and then used on the sending side while the
//    receiving thread may read or write it. Sending marks
//    the value sent; later reads and writes through the
//    variable or an alias are rejected. Scalars, strings,
//    channels and futures are exempt (copied or internally
//    synchronised), and rebinding the variable to a fresh
//    value is legal.
//
// Summaries are a may-analysis over the whole program: for each
// function, which parameters it may write through, which
// function parameters it may call, which parameters escape
// to another thread (spawn capture, async argument), which
// are sent through a channel, and which function parameters
// it may call on another thread. They are computed to a
// fixpoint before body checking, so recursive and mutually
// recursive helpers are covered.

#[derive(Clone, Default)]
struct FnSummary {
    mutated: std::collections::HashSet<usize>,
    calls: std::collections::HashSet<usize>,
    /// Parameters another thread may read after/during the
    /// call: captured by a spawn closure, passed to an async
    /// function, or captured by a handler run elsewhere.
    escaped: std::collections::HashSet<usize>,
    /// Parameters sent through a channel: the receiving
    /// thread may read and write them.
    sent: std::collections::HashSet<usize>,
    /// Function parameters that may be called on another
    /// thread (spawned, sent through a channel, served).
    spawned_calls: std::collections::HashSet<usize>,
}

fn race_error(pos: usize, name: &str) -> Error {
    Error::new(
        pos,
        "E233",
        format!(
            "data race: '{name}' is captured by spawn and written inside it; send the value through a channel or return it from the spawn closure instead"
        ),
    )
}

fn race_unknown_error(pos: usize) -> Error {
    Error::new(
        pos,
        "E233",
        "data race: spawn cannot check the captures of this function value; spawn a closure or named function defined here, or use an async function",
    )
}

fn type_may_share(ty: &Type) -> bool {
    match ty {
        Type::Record(_) | Type::Map(_) | Type::Func(..) | Type::Ptr(_) => true,
        Type::Array(item) | Type::Optional(item) => type_may_share(item),
        Type::Tuple(items) => items.iter().any(type_may_share),
        Type::Result(ok, err) => type_may_share(ok) || type_may_share(err),
        _ => false,
    }
}

fn is_channel_or_future(ty: &Type) -> bool {
    match ty {
        Type::Record(name) => matches!(
            split_mangled(name),
            Some(("Channel" | "Future", args)) if args.len() == 1
        ),
        Type::Optional(inner) => is_channel_or_future(inner),
        _ => false,
    }
}

struct RaceCtx<'a, 'b> {
    program: &'a [Function],
    ids: &'b HashMap<&'a str, usize>,
    records: &'b HashMap<&'a str, &'a RecordDecl>,
    summaries: &'b HashMap<String, FnSummary>,
    captures: &'b HashMap<String, Vec<(String, Type)>>,
    closure_env:
        &'b HashMap<String, HashMap<String, Vec<Option<String>>>>,
}

#[derive(Clone, PartialEq)]
enum RaceMode {
    Spawn,
    Summary,
    Body,
}

struct RaceWalk<'a, 'b> {
    ctx: &'a RaceCtx<'a, 'b>,
    mode: RaceMode,
    /// Path ("counter", "box.item", "xs.*") -> origin label: the
    /// captured variable name in spawn mode, "#<param>" in
    /// summary mode.
    taint: HashMap<String, String>,
    bound: Vec<String>,
    types: HashMap<String, Type>,
    closures: HashMap<String, Vec<Option<String>>>,
    params: Vec<String>,
    marked_mutated: std::collections::HashSet<usize>,
    marked_calls: std::collections::HashSet<usize>,
    marked_escaped: std::collections::HashSet<usize>,
    marked_sent: std::collections::HashSet<usize>,
    marked_spawned_calls: std::collections::HashSet<usize>,
    visiting: Vec<String>,
    /// Handler lambdas whose captures are being marked live
    /// by spawned_handler_kind, so a closure capturing a
    /// closure that captures it back terminates.
    handler_visiting: Vec<String>,
    /// Body mode: identity ("counter#3", or a plain capture
    /// name for a handler defined elsewhere) -> how another
    /// thread may reach it: "spawn", "async", "handler",
    /// "escape" (may read) or "sent" (may read and write).
    live: HashMap<String, String>,
    /// Body mode: future identity -> live identities that
    /// awaiting that future joins.
    holds: HashMap<String, Vec<String>>,
    next_id: usize,
    /// Summary mode: depth inside a spawn closure body.
    in_spawn: usize,
    loop_depth: usize,
    /// Live identities from the spawn/async/escaping call
    /// being evaluated, consumed by the let/assignment that
    /// binds its future.
    pending: Vec<String>,
    /// Flat-chain fold: spine levels already walked, by node
    /// position, so one level at a time can run the ordinary
    /// recursive arm without re-walking the chain below it.
    chain_visited: std::collections::HashSet<usize>,
    chain_level: bool,
    /// type_guess memo by node position: a method chain asks
    /// for the receiver type at every level, and without the
    /// memo each ask re-walks the chain below it (quadratic).
    /// Cleared whenever the type environment changes.
    guess_cache: HashMap<usize, Option<Type>>,
}

impl<'a, 'b> RaceWalk<'a, 'b> {
    fn new(ctx: &'a RaceCtx<'a, 'b>, mode: RaceMode) -> Self {
        RaceWalk {
            ctx,
            mode,
            taint: HashMap::new(),
            bound: Vec::new(),
            types: HashMap::new(),
            closures: HashMap::new(),
            params: Vec::new(),
            marked_mutated: Default::default(),
            marked_calls: Default::default(),
            marked_escaped: Default::default(),
            marked_sent: Default::default(),
            marked_spawned_calls: Default::default(),
            visiting: Vec::new(),
            handler_visiting: Vec::new(),
            live: HashMap::new(),
            holds: HashMap::new(),
            next_id: 0,
            in_spawn: 0,
            loop_depth: 0,
            pending: Vec::new(),
            chain_visited: Default::default(),
            chain_level: false,
            guess_cache: HashMap::new(),
        }
    }
}

type RaceSnapshot = (
    HashMap<String, String>,
    HashMap<String, Type>,
    HashMap<String, Vec<Option<String>>>,
    HashMap<String, String>,
    HashMap<String, Vec<String>>,
);

impl<'a, 'b> RaceWalk<'a, 'b> {
    fn report(&mut self, pos: usize, origin: &str) -> Result<(), Error> {
        if self.mode == RaceMode::Summary {
            if let Some(index) = origin
                .strip_prefix('#')
                .and_then(|n| n.parse::<usize>().ok())
            {
                self.marked_mutated.insert(index);
            }
            return Ok(());
        }
        Err(race_error(pos, Self::label(origin)))
    }

    fn label(identity: &str) -> &str {
        match identity.split_once('#') {
            Some((name, rest)) if !name.is_empty()
                && rest.chars().all(|c| c.is_ascii_digit()) => name,
            _ => identity,
        }
    }

    fn report_live(&self, pos: usize, identity: &str) -> Result<(), Error> {
        let name = Self::label(identity);
        let kind = self.live.get(identity).map(String::as_str).unwrap_or("");
        let message = match kind {
            "sent" => format!(
                "data race: '{name}' is used here after it was sent through a channel; the receiving thread may be reading or writing it, so send a copy or a fresh value instead"
            ),
            "async" => format!(
                "data race: '{name}' is written here while an async function that received it may still be reading it; await the async future before writing '{name}', or send the value through a channel instead"
            ),
            "handler" => format!(
                "data race: '{name}' is written here while a handler that captured it may still be running on another thread; send the value through a channel or return it from the handler instead"
            ),
            "escape" => format!(
                "data race: '{name}' is written here while another thread that received it may still be reading it; await the future before writing '{name}', or send the value through a channel instead"
            ),
            _ => format!(
                "data race: '{name}' is written here while a spawn closure that captured it may still be reading it; await the spawn future before writing '{name}', or send the value through a channel instead"
            ),
        };
        Err(Error::new(pos, "E233", message))
    }

    /// Mark an identity as reachable from another thread.
    /// "sent" upgrades any weaker kind; a future identity
    /// records what awaiting it joins (sent is never joined
    /// by an await: the receiver is not tied to a future).
    fn mark_live(&mut self, identity: &str, kind: &str, future: Option<&str>) {
        if self.mode == RaceMode::Summary {
            if let Some(index) = identity
                .strip_prefix('#')
                .and_then(|n| n.parse::<usize>().ok())
            {
                if kind == "sent" {
                    self.marked_sent.insert(index);
                } else {
                    self.marked_escaped.insert(index);
                }
            }
            return;
        }
        if self.mode != RaceMode::Body {
            return;
        }
        let entry = self.live.entry(identity.to_string()).or_default();
        if entry.is_empty() || kind == "sent" {
            *entry = kind.to_string();
        }
        if kind != "sent" && kind != "handler" {
            if !self.pending.iter().any(|h| h == identity) {
                self.pending.push(identity.to_string());
            }
            if let Some(future) = future {
                let held = self.holds.entry(future.to_string()).or_default();
                if !held.iter().any(|h| h == identity) {
                    held.push(identity.to_string());
                }
            }
        }
    }

    fn report_unknown_fn(&mut self, pos: usize, name: &str) -> Result<(), Error> {
        if self.mode == RaceMode::Summary {
            if let Some(index) = self.params.iter().position(|p| p == name) {
                self.marked_calls.insert(index);
                if self.in_spawn > 0 {
                    self.marked_spawned_calls.insert(index);
                }
            }
            return Ok(());
        }
        if self.mode == RaceMode::Body {
            // Calling an unknown handler on this thread is
            // sequential and legal while nothing is live; it
            // may write its captures, so it cannot run while
            // a spawn/async/handler may be reading them.
            if self.live.is_empty() {
                return Ok(());
            }
            return Err(Error::new(
                pos,
                "E233",
                format!(
                    "data race: '{name}' is a function value of unknown origin called while another thread may still be running; its captures cannot be checked, so await the spawn future first or call a closure defined here instead"
                ),
            ));
        }
        Err(Error::new(
            pos,
            "E233",
            format!(
                "data race: '{name}' is a function value of unknown origin called inside spawn; its captures cannot be checked, so call a closure or named function defined here instead"
            ),
        ))
    }

    fn path_of(e: &Expr) -> Option<String> {
        // Collect segments down the field/index spine and join
        // once: formatting per level copies the growing path
        // every time, which is quadratic in chain length.
        let mut segments: Vec<&str> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Var(name) => {
                    segments.push(name.as_str());
                    break;
                }
                ExprKind::Field(inner, field) | ExprKind::OptField(inner, field) => {
                    segments.push(field.as_str());
                    cur = inner;
                }
                ExprKind::Index(inner, _) => {
                    segments.push("*");
                    cur = inner;
                }
                ExprKind::Move(inner) | ExprKind::Borrow(inner) => cur = inner,
                _ => return None,
            }
        }
        segments.reverse();
        Some(segments.join("."))
    }

    fn taint_of_path(&self, path: &str) -> Option<String> {
        // Longest tainted prefix of `path`. Scanning the keys
        // (few) beats hashing every prefix of a long field
        // chain, which is quadratic in the path length.
        let mut best: Option<(&String, &String)> = None;
        for (key, origin) in &self.taint {
            let is_prefix = path == key
                || (path.len() > key.len()
                    && path.starts_with(key.as_str())
                    && path.as_bytes()[key.len()] == b'.');
            if is_prefix
                && best.is_none_or(|(best_key, _)| key.len() > best_key.len())
            {
                best = Some((key, origin));
            }
        }
        best.map(|(_, origin)| origin.clone())
    }

    /// Origin of shared state an expression value may carry: a
    /// tainted path, or a literal container holding one.
    fn taint_of_expr(&self, e: &Expr) -> Option<String> {
        if let Some(path) = Self::path_of(e) {
            if let Some(origin) = self.taint_of_path(&path) {
                return Some(origin);
            }
        }
        match &e.kind {
            ExprKind::Record(_, fields) => {
                fields.iter().find_map(|(_, v)| self.taint_of_expr(v))
            }
            ExprKind::Map(entries) => entries
                .iter()
                .find_map(|(k, v)| self.taint_of_expr(k).or_else(|| self.taint_of_expr(v))),
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                items.iter().find_map(|v| self.taint_of_expr(v))
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => self.taint_of_expr(inner),
            _ => None,
        }
    }

    fn type_of_path(&self, path: &str) -> Option<Type> {
        let mut parts = path.split('.');
        let root = parts.next()?;
        let mut ty = self.types.get(root)?.clone();
        for part in parts {
            ty = match (&ty, part) {
                (Type::Optional(inner), _) => {
                    let inner = (**inner).clone();
                    self.field_type_of(&inner, part)?
                }
                _ => self.field_type_of(&ty, part)?,
            };
        }
        Some(ty)
    }

    fn field_type_of(&self, ty: &Type, part: &str) -> Option<Type> {
        match ty {
            Type::Record(name) => {
                if part == "*" {
                    return None;
                }
                let base = split_mangled(name).map_or(name.as_str(), |(b, _)| b);
                let mut current = base;
                loop {
                    let decl = self.ctx.records.get(current)?;
                    if let Some((_, field_ty)) =
                        decl.fields.iter().find(|(n, _)| n == part)
                    {
                        return Some(field_ty.clone());
                    }
                    current = decl.parent.as_deref()?;
                }
            }
            Type::Array(item) if part == "*" => Some((**item).clone()),
            Type::Map(value) if part == "*" => Some((**value).clone()),
            Type::Optional(inner) => self.field_type_of(inner, part),
            _ => None,
        }
    }

    fn type_guess(&mut self, e: &Expr) -> Option<Type> {
        if let Some(cached) = self.guess_cache.get(&e.pos) {
            return cached.clone();
        }
        let guessed = self.type_guess_inner(e);
        self.guess_cache.insert(e.pos, guessed.clone());
        guessed
    }

    fn type_guess_inner(&mut self, e: &Expr) -> Option<Type> {
        // Iterative spine walk: binary/method chains guess
        // from their leftmost operand, and recursing per link
        // overflows on a long flat chain. Wrappers that
        // transform the operand type (array/map literal,
        // channel/future method, await) stack up and apply
        // on the way back; the memo is consulted at each step
        // so a method chain stays linear.
        enum Wrap<'a> {
            Array,
            Map,
            Method(&'a str),
            Await,
        }
        let mut wraps: Vec<Wrap> = Vec::new();
        let mut cur = e;
        let mut base: Option<Type> = loop {
            if cur.pos != e.pos {
                if let Some(cached) = self.guess_cache.get(&cur.pos) {
                    break cached.clone();
                }
            }
            match &cur.kind {
                ExprKind::Int(_) => break Some(Type::Int),
                ExprKind::Float(_) => break Some(Type::Float),
                ExprKind::Bool(_) => break Some(Type::Bool),
                ExprKind::Str(_) | ExprKind::Template(_) => break Some(Type::Str),
                ExprKind::Binary(op, left, _) => match op.as_str() {
                    "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" => {
                        break Some(Type::Bool)
                    }
                    _ => cur = left,
                },
                ExprKind::Unary(op, inner) => {
                    if op == "!" {
                        break Some(Type::Bool);
                    }
                    cur = inner;
                }
                ExprKind::Record(name, _) => {
                    break Some(Type::Record(name.clone()))
                }
                ExprKind::Call(name, _) if name.starts_with("channel[") => {
                    let Some(inner) = name
                        .strip_prefix("channel[")
                        .and_then(|rest| rest.strip_suffix(']'))
                    else {
                        break None;
                    };
                    break parse_type_text(inner)
                        .map(|(ty, _)| Type::Record(mangle("Channel", &[ty])));
                }
                ExprKind::Call(name, _) if name == "spawn" => {
                    break Some(Type::Record(mangle("Future", &[Type::Int])))
                }
                ExprKind::Call(name, _) => {
                    let Some(&index) = self.ctx.ids.get(name.as_str()) else {
                        break None;
                    };
                    let f = &self.ctx.program[index];
                    let Some(ret) = f.ret.clone() else {
                        break None;
                    };
                    break Some(if f.is_async {
                        Type::Record(mangle("Future", &[ret]))
                    } else {
                        ret
                    });
                }
                ExprKind::MethodCall(object, method, _, _) => {
                    wraps.push(Wrap::Method(method.as_str()));
                    cur = object;
                }
                ExprKind::Await(inner) => {
                    wraps.push(Wrap::Await);
                    cur = inner;
                }
                ExprKind::Array(items) => match items.first() {
                    Some(item) => {
                        wraps.push(Wrap::Array);
                        cur = item;
                    }
                    None => break None,
                },
                ExprKind::Map(entries) => match entries.first() {
                    Some((_, value)) => {
                        wraps.push(Wrap::Map);
                        cur = value;
                    }
                    None => break None,
                },
                ExprKind::Tuple(items) => {
                    let mut tys = Vec::new();
                    let mut complete = true;
                    for item in items {
                        match self.type_guess(item) {
                            Some(ty) => tys.push(ty),
                            None => {
                                complete = false;
                                break;
                            }
                        }
                    }
                    break complete.then_some(Type::Tuple(tys));
                }
                ExprKind::Var(name) if name.starts_with("__lambda_") => {
                    let Some(&index) = self.ctx.ids.get(name.as_str()) else {
                        break None;
                    };
                    let f = &self.ctx.program[index];
                    let params =
                        f.args.iter().map(|(_, ty)| ty.clone()).collect();
                    break Some(Type::Func(
                        params,
                        Box::new(f.ret.clone().unwrap_or(Type::Void)),
                    ));
                }
                ExprKind::Var(name) => break self.types.get(name).cloned(),
                ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                    cur = inner;
                }
                ExprKind::Choose(_, yes, _) => cur = yes,
                _ => {
                    break Self::path_of(cur)
                        .and_then(|path| self.type_of_path(&path))
                }
            }
        };
        while let Some(wrap) = wraps.pop() {
            let ty = base?;
            base = match wrap {
                Wrap::Array => Some(Type::Array(Box::new(ty))),
                Wrap::Map => Some(Type::Map(Box::new(ty))),
                Wrap::Method(method) => {
                    let Type::Record(record) = &ty else {
                        return None;
                    };
                    let (record_base, args) = split_mangled(record)?;
                    match (record_base, method) {
                        ("Channel", "recv" | "try_recv") => {
                            args.into_iter().next()
                        }
                        ("Future", "wait" | "ready") => Some(Type::Bool),
                        _ => None,
                    }
                }
                Wrap::Await => match ty {
                    Type::Record(record) => {
                        let (record_base, args) = split_mangled(&record)?;
                        if record_base == "Future" {
                            args.into_iter().next()
                        } else {
                            None
                        }
                    }
                    _ => None,
                },
            };
        }
        base
    }

    /// Identity of the shareable value an expression may
    /// carry, for the body pass: a record/map/function/ptr
    /// path, or a literal container holding one. Scalars,
    /// strings, channels and futures carry none: they are
    /// copied or internally synchronised. An unknown type
    /// is treated as shareable when the value is a bound
    /// local or already tracked, so a received record whose
    /// type could not be guessed is still protected.
    fn identity_of_expr(&mut self, e: &Expr) -> Option<String> {
        // A closure literal itself is not shareable state:
        // its captures are tracked separately when it escapes
        // (spawned_handler / spawned_stored), so sending a
        // capture-free closure in a container must not leave a
        // live identity behind.
        if matches!(&e.kind, ExprKind::Var(name)
            if name.starts_with("__lambda_"))
        {
            return None;
        }
        if let Some(path) = Self::path_of(e) {
            let ty = self.type_of_path(&path)
                .or_else(|| self.type_guess(e));
            match &ty {
                Some(ty) if is_channel_or_future(ty) => return None,
                Some(ty) if !type_may_share(ty) => return None,
                Some(_) => {}
                None => {
                    let root = path.split('.').next().unwrap_or("");
                    if !self.bound.iter().any(|b| b == root)
                        && !self.taint.contains_key(&path)
                        && !self.taint.contains_key(root)
                    {
                        return None;
                    }
                }
            }
            if let Some(origin) = self.taint_of_path(&path) {
                return Some(origin);
            }
            return Some(path.split('.').next().unwrap_or("").to_string());
        }
        match &e.kind {
            ExprKind::Record(_, fields) => fields
                .iter()
                .find_map(|(_, v)| self.identity_of_expr(v)),
            ExprKind::Map(entries) => entries.iter().find_map(|(k, v)| {
                self.identity_of_expr(k)
                    .or_else(|| self.identity_of_expr(v))
            }),
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                items.iter().find_map(|v| self.identity_of_expr(v))
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                self.identity_of_expr(inner)
            }
            _ => None,
        }
    }

    /// Body mode: reading a sent value races with the
    /// receiver; reading a merely live value is fine.
    fn check_read(&mut self, pos: usize, e: &Expr) -> Result<(), Error> {
        if self.mode != RaceMode::Body {
            return Ok(());
        }
        if let Some(identity) = self.identity_of_expr(e) {
            if self.live.get(&identity).map(String::as_str)
                == Some("sent")
            {
                return self.report_live(pos, &identity);
            }
        }
        Ok(())
    }

    /// Body mode: writing through a path whose identity is
    /// live (another thread may read it) or sent.
    fn check_write_path(
        &self,
        pos: usize,
        path: &str,
    ) -> Result<(), Error> {
        if self.mode != RaceMode::Body {
            return Ok(());
        }
        let identity = self
            .taint_of_path(path)
            .unwrap_or_else(|| {
                path.split('.').next().unwrap_or("").to_string()
            });
        if self.live.contains_key(&identity) {
            return self.report_live(pos, &identity);
        }
        Ok(())
    }

    fn binding_of(&self, e: &Expr) -> Vec<Option<String>> {
        match &e.kind {
            ExprKind::Var(name) if name.starts_with("__lambda_") => {
                vec![Some(name.clone())]
            }
            ExprKind::Var(name)
                if !self.bound.iter().any(|b| b == name)
                    && !self.taint.contains_key(name)
                    && self.ctx.ids.contains_key(name.as_str()) =>
            {
                vec![Some(name.clone())]
            }
            ExprKind::Var(name) => self
                .closures
                .get(name)
                .cloned()
                .unwrap_or_else(|| vec![None]),
            // A closure chosen by a ternary is one of the two
            // branch closures; both are checked.
            ExprKind::Choose(_, yes, no) => {
                let mut out = self.binding_of(yes);
                for item in self.binding_of(no) {
                    if !out.contains(&item) {
                        out.push(item);
                    }
                }
                out
            }
            ExprKind::Index(container, _) => {
                self.element_binding_of(container)
            }
            ExprKind::Field(inner, field)
            | ExprKind::OptField(inner, field) => {
                if let ExprKind::Record(_, fields) = &inner.kind {
                    for (name, value) in fields {
                        if name == field {
                            return self.binding_of(value);
                        }
                    }
                }
                match Self::path_of(e) {
                    Some(path) => self
                        .closures
                        .get(&path)
                        .cloned()
                        .unwrap_or_else(|| vec![None]),
                    None => vec![None],
                }
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                self.binding_of(inner)
            }
            _ => match Self::path_of(e) {
                // A handler stored in a container: bindings
                // are tracked by path ("jobs.*", "h.cb").
                Some(path) => self
                    .closures
                    .get(&path)
                    .cloned()
                    .unwrap_or_else(|| vec![None]),
                None => vec![None],
            },
        }
    }

    /// Bindings of the elements of a container expression:
    /// a literal's items, a stored container's "path.*"
    /// bindings, or the elements an append/concat combines.
    fn element_binding_of(&self, e: &Expr) -> Vec<Option<String>> {
        let union = |mut out: Vec<Option<String>>,
                     items: Vec<Option<String>>| {
            for item in items {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
            out
        };
        match &e.kind {
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                let mut out = Vec::new();
                for item in items {
                    out = union(out, self.binding_of(item));
                }
                if out.is_empty() { vec![None] } else { out }
            }
            ExprKind::Map(entries) => {
                let mut out = Vec::new();
                for (_, value) in entries {
                    out = union(out, self.binding_of(value));
                }
                if out.is_empty() { vec![None] } else { out }
            }
            ExprKind::Choose(_, yes, no) => union(
                self.element_binding_of(yes),
                self.element_binding_of(no),
            ),
            ExprKind::Call(name, args)
                if name == "append"
                    && args.len() == 2
                    && !self.ctx.ids.contains_key(name.as_str())
                    && !self.bound.iter().any(|b| b == name) =>
            {
                union(
                    self.element_binding_of(&args[0]),
                    self.binding_of(&args[1]),
                )
            }
            ExprKind::Call(name, args)
                if name == "concat"
                    && args.len() == 2
                    && !self.ctx.ids.contains_key(name.as_str())
                    && !self.bound.iter().any(|b| b == name) =>
            {
                union(
                    self.element_binding_of(&args[0]),
                    self.element_binding_of(&args[1]),
                )
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                self.element_binding_of(inner)
            }
            _ => match Self::path_of(e) {
                Some(path) => self
                    .closures
                    .get(&format!("{path}.*"))
                    .cloned()
                    .unwrap_or_else(|| vec![None]),
                None => vec![None],
            },
        }
    }

    fn store_binding(&mut self, path: &str, binding: Vec<Option<String>>) {
        let entry = self.closures.entry(path.to_string()).or_default();
        for item in binding {
            if !entry.contains(&item) {
                entry.push(item);
            }
        }
    }

    /// Record closure bindings and alias identities held
    /// inside a container literal bound to `path`.
    fn store_container(&mut self, path: &str, e: &Expr) {
        match &e.kind {
            ExprKind::Record(_, fields) => {
                for (field, value) in fields {
                    let sub = format!("{path}.{field}");
                    self.store_value(&sub, value);
                }
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                for item in items {
                    self.store_value(&format!("{path}.*"), item);
                }
            }
            ExprKind::Map(entries) => {
                for (_, value) in entries {
                    self.store_value(&format!("{path}.*"), value);
                }
            }
            _ => {}
        }
    }

    fn store_value(&mut self, path: &str, e: &Expr) {
        if matches!(self.type_guess(e), Some(Type::Func(..)))
            || matches!(&e.kind, ExprKind::Var(n) if n.starts_with("__lambda_"))
            || Self::path_of(e)
                .is_some_and(|p| self.closures.contains_key(&p))
        {
            let binding = self.binding_of(e);
            self.store_binding(path, binding);
        }
        if self.mode == RaceMode::Body {
            if let Some(identity) = self.identity_of_expr(e) {
                self.taint.insert(path.to_string(), identity);
            }
        }
        self.store_container(path, e);
        self.store_append_bindings(path, e);
    }

    // append/concat build a container from known elements:
    // their handler bindings live under "path.*" too, so a
    // stored closure reached through append is checked
    // like one stored in a literal.
    fn store_append_bindings(&mut self, path: &str, e: &Expr) {
        if let ExprKind::Call(name, args) = &e.kind {
            if (name == "append" || name == "concat")
                && args.len() == 2
                && !self.ctx.ids.contains_key(name.as_str())
                && !self.bound.iter().any(|b| b == name)
            {
                let binding = self.element_binding_of(e);
                if binding.iter().any(|item| item.is_some()) {
                    self.store_binding(&format!("{path}.*"), binding);
                }
            }
        }
    }

    fn bind(&mut self, name: &str, ty: Option<Type>) {
        self.guess_cache.clear();
        if name == "_" {
            return;
        }
        self.bound.push(name.to_string());
        if let Some(ty) = ty {
            self.types.insert(name.to_string(), ty);
        } else if self.mode == RaceMode::Body {
            self.types.remove(name);
        }
        if self.mode == RaceMode::Body {
            self.next_id += 1;
            let identity = format!("{name}#{}", self.next_id);
            self.taint.insert(name.to_string(), identity);
            self.closures.retain(|path, _| {
                path != name && !path.starts_with(&format!("{name}."))
            });
        }
    }

    fn scope_mark(&self) -> usize {
        self.bound.len()
    }

    fn scope_restore(&mut self, mark: usize) {
        self.guess_cache.clear();
        let removed: Vec<String> = self.bound.drain(mark..).collect();
        for name in removed {
            self.taint.retain(|path, _| {
                path != &name && !path.starts_with(&format!("{name}."))
            });
            self.types.remove(&name);
            self.closures.retain(|path, _| {
                path != &name && !path.starts_with(&format!("{name}."))
            });
        }
    }

    /// Walk a lambda body in the current taint context. `args`
    /// are the call arguments when the lambda is invoked here:
    /// a parameter receiving shared state becomes tainted with
    /// that origin. Free variables keep the taint they have in
    /// the enclosing context (captures of the spawn closure, or
    /// parameters of the function being summarised).
    fn walk_lambda(
        &mut self,
        name: &str,
        pos: usize,
        args: Option<&[Expr]>,
    ) -> Result<(), Error> {
        let Some(&index) = self.ctx.ids.get(name) else {
            return Ok(());
        };
        if self.visiting.iter().any(|v| v == name) {
            return Ok(());
        }
        let lambda = &self.ctx.program[index];
        let saved_taint = self.taint.clone();
        let saved_bound = self.bound.clone();
        let saved_types = self.types.clone();
        let saved_closures = self.closures.clone();
        let saved_pending = std::mem::take(&mut self.pending);
        self.visiting.push(name.to_string());
        // Captures of a lambda defined outside this walk are
        // shared with the enclosing thread: writes to them are
        // writes to captured state. Captures already bound or
        // tainted here keep their current meaning.
        if let Some(captures) = self.ctx.captures.get(name) {
            for (capture, ty) in captures {
                if !self.bound.iter().any(|b| b == capture)
                    && !self.taint.contains_key(capture)
                {
                    self.taint.insert(capture.clone(), capture.clone());
                    self.types.insert(capture.clone(), ty.clone());
                }
            }
        }
        if let Some(env) = self.ctx.closure_env.get(name) {
            for (path, binding) in env {
                self.closures
                    .entry(path.clone())
                    .or_insert_with(|| binding.clone());
            }
        }
        for (i, (param, ty)) in lambda.args.iter().enumerate() {
            // Identity of the argument must be read before
            // the parameter shadows any same-named local.
            let origin = args.and_then(|a| a.get(i)).and_then(|arg| {
                if self.mode == RaceMode::Body {
                    self.identity_of_expr(arg)
                } else {
                    self.taint_of_expr(arg)
                }
            });
            self.bind(param, Some(ty.clone()));
            if let Some(origin) = origin {
                self.taint.insert(param.clone(), origin);
            }
            if matches!(ty, Type::Func(..))
                && !self.closures.contains_key(param)
            {
                self.closures.insert(param.clone(), vec![None]);
            }
        }
        let result = self.block(&lambda.body);
        self.visiting.pop();
        self.taint = saved_taint;
        self.bound = saved_bound;
        self.types = saved_types;
        self.closures = saved_closures;
        self.pending = saved_pending;
        let _ = pos;
        result
    }

    /// A function value is called, passed on, or stored: every
    /// lambda it may hold is walked in this context.
    fn escape_fn_var(
        &mut self,
        name: &str,
        pos: usize,
        args: Option<&[Expr]>,
    ) -> Result<(), Error> {
        let bindings = self.closures.get(name).cloned();
        match bindings {
            Some(list) => {
                for binding in list {
                    match binding {
                        Some(fname) if fname.starts_with("__lambda_") => {
                            self.walk_lambda(&fname, pos, args)?;
                        }
                        Some(fname) => {
                            if let Some(call_args) = args {
                                let summary = self.summary_of(&fname);
                                self.check_call_args(
                                    pos,
                                    summary.as_ref(),
                                    call_args,
                                    0,
                                )?;
                            }
                        }
                        None => self.report_unknown_fn(pos, name)?,
                    }
                }
                Ok(())
            }
            None => self.report_unknown_fn(
                pos,
                name.split('.').next().unwrap_or(name),
            ),
        }
    }

    fn escape_fn_expr(
        &mut self,
        e: &Expr,
        pos: usize,
        args: Option<&[Expr]>,
    ) -> Result<(), Error> {
        match &e.kind {
            ExprKind::Var(name) if name.starts_with("__lambda_") => {
                self.walk_lambda(name, pos, args)
            }
            ExprKind::Var(name) => self.escape_fn_var(name, pos, args),
            _ => {
                let path = Self::path_of(e).unwrap_or_default();
                for binding in self.binding_of(e) {
                    match binding {
                        Some(fname) if fname.starts_with("__lambda_") => {
                            self.walk_lambda(&fname, pos, args)?;
                        }
                        Some(fname) => {
                            if let Some(call_args) = args {
                                let summary = self.summary_of(&fname);
                                self.check_call_args(
                                    pos,
                                    summary.as_ref(),
                                    call_args,
                                    0,
                                )?;
                            }
                        }
                        None => self.report_unknown_fn(
                            pos,
                            path.split('.').next().unwrap_or("handler"),
                        )?,
                    }
                }
                Ok(())
            }
        }
    }

    /// A handler that may run on another thread: spawned,
    /// sent through a channel, or served. Its body is
    /// checked like a spawn closure (writing a capture is
    /// rejected) and its captures stay live here.
    fn spawned_handler(
        &mut self,
        e: &Expr,
        pos: usize,
    ) -> Result<(), Error> {
        self.spawned_handler_kind(e, pos, "handler")
    }

    fn spawned_handler_kind(
        &mut self,
        e: &Expr,
        pos: usize,
        kind: &str,
    ) -> Result<(), Error> {
        for binding in self.binding_of(e) {
            match binding {
                Some(fname) if fname.starts_with("__lambda_") => {
                    if self.handler_visiting.iter().any(|v| v == &fname) {
                        continue;
                    }
                    self.handler_visiting.push(fname.clone());
                    let result = (|| {
                        if let Some(captures) =
                            self.ctx.captures.get(&fname).cloned()
                        {
                            for (capture, ty) in &captures {
                                if is_channel_or_future(ty) {
                                    continue;
                                }
                                let identity = self
                                    .taint
                                    .get(capture)
                                    .cloned()
                                    .unwrap_or_else(|| capture.clone());
                                if kind != "serve" {
                                    self.mark_live(
                                        &identity, kind, None,
                                    );
                                }
                                // A captured closure (or a
                                // container holding handlers)
                                // reads its own captures on
                                // this thread too: mark them
                                // live with the same kind, so
                                // spawn(fn = get()) keeps
                                // what get reads live until
                                // the spawn future is awaited,
                                // exactly like a direct
                                // capture.
                                self.spawned_capture(
                                    capture, pos, kind,
                                )?;
                            }
                        }
                        let saved = std::mem::replace(
                            &mut self.mode,
                            RaceMode::Spawn,
                        );
                        let result =
                            self.walk_lambda(&fname, pos, None);
                        self.mode = saved;
                        result
                    })();
                    self.handler_visiting.pop();
                    result?;
                }
                Some(_) => {}
                None => {
                    if self.mode == RaceMode::Summary {
                        if let Some(path) = Self::path_of(e) {
                            let root =
                                path.split('.').next().unwrap_or("");
                            if let Some(index) =
                                self.params.iter().position(|p| p == root)
                            {
                                self.marked_spawned_calls.insert(index);
                                self.marked_calls.insert(index);
                            }
                        }
                    } else {
                        return Err(race_unknown_error(pos));
                    }
                }
            }
        }
        Ok(())
    }

    /// Known handlers stored under a container root that is
    /// escaping to another thread (captured by spawn, sent,
    /// passed to an async/escaping callee, served).
    fn spawned_stored(
        &mut self,
        root: &str,
        pos: usize,
    ) -> Result<(), Error> {
        self.spawned_stored_kind(root, pos, "handler")
    }

    fn spawned_stored_kind(
        &mut self,
        root: &str,
        pos: usize,
        kind: &str,
    ) -> Result<(), Error> {
        let prefix = format!("{root}.");
        let paths: Vec<String> = self
            .closures
            .keys()
            .filter(|path| path.starts_with(&prefix))
            .cloned()
            .collect();
        for path in paths {
            if let Some(bindings) = self.closures.get(&path).cloned() {
                for binding in bindings {
                    if let Some(fname) = binding {
                        if fname.starts_with("__lambda_") {
                            let var = Expr {
                                pos,
                                kind: ExprKind::Var(fname),
                            };
                            self.spawned_handler_kind(
                                &var, pos, kind,
                            )?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// A name captured by a handler running on another
    /// thread: if it is itself a known closure, or a
    /// container holding known handlers, those handlers
    /// run there too and their captures stay live with
    /// the same kind (spawn stays spawn, so the wording
    /// names the spawn closure and awaiting its future
    /// joins the reader).
    fn spawned_capture(
        &mut self,
        name: &str,
        pos: usize,
        kind: &str,
    ) -> Result<(), Error> {
        let known_closure = self.closures.get(name).is_some_and(|list| {
            list.iter().any(|binding| {
                binding
                    .as_deref()
                    .is_some_and(|f| f.starts_with("__lambda_"))
            })
        });
        if known_closure {
            let var = Expr {
                pos,
                kind: ExprKind::Var(name.to_string()),
            };
            self.spawned_handler_kind(&var, pos, kind)?;
        }
        self.spawned_stored_kind(name, pos, kind)
    }

    /// Handlers nested in a literal container that escapes to
    /// another thread (sent through a channel, or handed to a
    /// callee whose summary sends/escapes the argument): each
    /// closure element is a spawned handler, exactly like a
    /// bare function value in the same position.
    fn spawned_container_closures(
        &mut self,
        e: &Expr,
        pos: usize,
    ) -> Result<(), Error> {
        match &e.kind {
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                for item in items {
                    self.spawned_container_closures(item, pos)?;
                }
                Ok(())
            }
            ExprKind::Record(_, fields) => {
                for (_, value) in fields {
                    self.spawned_container_closures(value, pos)?;
                }
                Ok(())
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    self.spawned_container_closures(key, pos)?;
                    self.spawned_container_closures(value, pos)?;
                }
                Ok(())
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                self.spawned_container_closures(inner, pos)
            }
            _ => {
                let is_fn = matches!(
                    self.type_guess(e),
                    Some(Type::Func(..))
                ) || Self::path_of(e).is_some_and(|path| {
                    self.closures.contains_key(&path)
                }) || matches!(&e.kind, ExprKind::Var(n)
                    if n.starts_with("__lambda_"));
                if is_fn {
                    self.spawned_handler(e, e.pos)
                } else {
                    Ok(())
                }
            }
        }
    }

    fn summary_of(&self, name: &str) -> Option<FnSummary> {
        if let Some(summary) = self.ctx.summaries.get(name) {
            return Some(summary.clone());
        }
        let base = split_mangled(name).map(|(b, _)| b.to_string())?;
        self.ctx.summaries.get(&base).cloned()
    }

    fn method_summary(
        &self,
        receiver_ty: Option<&Type>,
        method: &str,
    ) -> Option<FnSummary> {
        if receiver_ty.is_some_and(is_channel_or_future) {
            return Some(FnSummary::default());
        }
        if let Some(Type::Record(record)) = receiver_ty {
            let full = format!("{record}.{method}");
            if let Some(summary) = self.summary_of(&full) {
                return Some(summary);
            }
            if let Some((base, _)) = split_mangled(record) {
                if let Some(summary) = self.summary_of(&format!("{base}.{method}")) {
                    return Some(summary);
                }
            }
            // Inherited method: walk the parent chain.
            let base = split_mangled(record).map_or(record.as_str(), |(b, _)| b);
            let mut current = base;
            while let Some(decl) = self.ctx.records.get(current) {
                if let Some(summary) =
                    self.summary_of(&format!("{current}.{method}"))
                {
                    return Some(summary);
                }
                match decl.parent.as_deref() {
                    Some(parent) => current = parent,
                    None => break,
                }
            }
            // Interface receiver: any implementation may run.
            if self
                .ctx
                .records
                .get(base)
                .is_some_and(|d| d.is_interface)
            {
                let mut merged = FnSummary::default();
                for (name, summary) in self.ctx.summaries {
                    if name.rsplit('.').next() == Some(method) && name.contains('.')
                    {
                        merged.mutated.extend(&summary.mutated);
                        merged.calls.extend(&summary.calls);
                        merged.escaped.extend(&summary.escaped);
                        merged.sent.extend(&summary.sent);
                        merged.spawned_calls
                            .extend(&summary.spawned_calls);
                    }
                }
                return Some(merged);
            }
            return None;
        }
        // Unknown receiver type: any method with this name may run.
        let mut merged: Option<FnSummary> = None;
        for (name, summary) in self.ctx.summaries {
            if name.rsplit('.').next() == Some(method) && name.contains('.') {
                let entry = merged.get_or_insert_with(FnSummary::default);
                entry.mutated.extend(&summary.mutated);
                entry.calls.extend(&summary.calls);
                entry.escaped.extend(&summary.escaped);
                entry.sent.extend(&summary.sent);
                entry.spawned_calls.extend(&summary.spawned_calls);
            }
        }
        merged
    }

    fn check_call_args(
        &mut self,
        pos: usize,
        summary: Option<&FnSummary>,
        args: &[Expr],
        offset: usize,
    ) -> Result<(), Error> {
        for (i, arg) in args.iter().enumerate() {
            let index = i + offset;
            let origin = self.identity_of_expr(arg).or_else(|| {
                if self.mode == RaceMode::Body {
                    None
                } else {
                    self.taint_of_expr(arg)
                }
            });
            if let Some(origin) = &origin {
                let writes = summary
                    .map(|s| s.mutated.contains(&index))
                    .unwrap_or(true);
                if writes {
                    if self.mode == RaceMode::Body {
                        if self.live.contains_key(origin) {
                            return self.report_live(pos, origin);
                        }
                    } else {
                        self.report(pos, origin)?;
                    }
                }
            }
            let is_fn = matches!(
                self.type_guess(arg),
                Some(Type::Func(..))
            ) || Self::path_of(arg)
                .is_some_and(|path| self.closures.contains_key(&path))
                || matches!(&arg.kind, ExprKind::Var(n)
                    if n.starts_with("__lambda_"));
            let root = Self::path_of(arg)
                .map(|path| {
                    path.split('.').next().unwrap_or("").to_string()
                })
                .unwrap_or_default();
            if summary.is_some_and(|s| s.sent.contains(&index)) {
                if let Some(origin) = &origin {
                    self.mark_live(origin, "sent", None);
                }
                if is_fn {
                    self.spawned_handler(arg, arg.pos)?;
                } else {
                    if !root.is_empty() {
                        self.spawned_stored(&root, pos)?;
                    }
                    self.spawned_container_closures(arg, pos)?;
                }
                continue;
            }
            if summary.is_some_and(|s| {
                s.spawned_calls.contains(&index)
                    || s.escaped.contains(&index)
            }) {
                if let Some(origin) = &origin {
                    if !is_fn {
                        self.mark_live(origin, "escape", None);
                    }
                }
                if is_fn {
                    self.spawned_handler_kind(arg, arg.pos, "escape")?;
                } else {
                    if !root.is_empty() {
                        self.spawned_stored(&root, pos)?;
                    }
                    self.spawned_container_closures(arg, pos)?;
                }
                continue;
            }
            // A function value handed to a callee that may
            // call it (or to an unknown callee) escapes into
            // that call, on this thread.
            let may_call = summary
                .map(|s| s.calls.contains(&index))
                .unwrap_or(true);
            if is_fn && may_call
                && !matches!(&arg.kind, ExprKind::Var(n)
                    if n.starts_with("__lambda_"))
            {
                self.escape_fn_expr(arg, arg.pos, None)?;
            }
        }
        Ok(())
    }

    fn block(&mut self, stmts: &[Stmt]) -> Result<(), Error> {
        let mark = self.scope_mark();
        let result = self.block_inner(stmts);
        self.scope_restore(mark);
        result
    }

    fn block_inner(&mut self, stmts: &[Stmt]) -> Result<(), Error> {
        for stmt in stmts {
            self.pending.clear();
            self.stmt(stmt)?;
        }
        self.pending.clear();
        Ok(())
    }

    /// Body-mode branch state: taint, types, closures,
    /// live and holds, merged as a may-union over branches
    /// (an await in one branch does not join a future on
    /// the path that skipped it).
    fn snapshot(&self) -> RaceSnapshot {
        (
            self.taint.clone(),
            self.types.clone(),
            self.closures.clone(),
            self.live.clone(),
            self.holds.clone(),
        )
    }

    fn restore(&mut self, snap: &RaceSnapshot) {
        self.guess_cache.clear();
        self.taint = snap.0.clone();
        self.types = snap.1.clone();
        self.closures = snap.2.clone();
        self.live = snap.3.clone();
        self.holds = snap.4.clone();
    }

    fn merge(&mut self, snap: RaceSnapshot) {
        for (k, v) in snap.0 {
            self.taint.entry(k).or_insert(v);
        }
        for (k, v) in snap.1 {
            self.types.entry(k).or_insert(v);
        }
        for (k, v) in snap.2 {
            self.store_binding(&k, v);
        }
        for (k, v) in snap.3 {
            let entry = self.live.entry(k).or_default();
            if entry.is_empty() || v == "sent" {
                *entry = v;
            }
        }
        for (k, v) in snap.4 {
            let held = self.holds.entry(k).or_default();
            for identity in v {
                if !held.contains(&identity) {
                    held.push(identity);
                }
            }
        }
    }

    fn branch_block(
        &mut self,
        before: &RaceSnapshot,
        stmts: &[Stmt],
    ) -> Result<RaceSnapshot, Error> {
        if self.mode == RaceMode::Body {
            self.restore(before);
        }
        self.block(stmts)?;
        Ok(self.snapshot())
    }

    fn take_pending_holds(&mut self, identity: &str) {
        if self.mode != RaceMode::Body || self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let held = self.holds.entry(identity.to_string()).or_default();
        for item in pending {
            if !held.contains(&item) {
                held.push(item);
            }
        }
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), Error> {
        match &stmt.kind {
            StmtKind::Let(name, annotation, e) => {
                let binding = self.binding_of(e);
                let identity = if self.mode == RaceMode::Body {
                    self.identity_of_expr(e)
                } else {
                    None
                };
                self.expr_bindable(e)?;
                let ty = annotation.clone().or_else(|| self.type_guess(e));
                let is_fn = matches!(ty, Some(Type::Func(..)))
                    || matches!(&e.kind, ExprKind::Var(n)
                        if n.starts_with("__lambda_"))
                    || Self::path_of(e).is_some_and(|path| {
                        self.closures.contains_key(&path)
                    });
                self.bind(name, ty);
                if self.mode == RaceMode::Body {
                    if let Some(identity) = identity {
                        self.taint.insert(name.clone(), identity);
                    }
                    self.copy_subtaint(e, name);
                    self.copy_subclosures(e, name);
                } else if let Some(origin) = self.taint_of_expr(e) {
                    self.taint.insert(name.clone(), origin);
                    self.copy_subtaint(e, name);
                    self.copy_subclosures(e, name);
                }
                if is_fn {
                    self.closures.insert(name.clone(), binding);
                }
                self.store_container(name, e);
                self.store_append_bindings(name, e);
                let identity = self
                    .taint
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| name.clone());
                self.take_pending_holds(&identity);
                Ok(())
            }
            StmtKind::LetPattern(names, _, e) => {
                self.expr(e)?;
                let origin = if self.mode == RaceMode::Body {
                    self.identity_of_expr(e)
                } else {
                    self.taint_of_expr(e)
                };
                let stored = Self::path_of(e).and_then(|path| {
                    self.closures.get(&format!("{path}.*")).cloned()
                });
                for name in names {
                    self.bind(name, None);
                    if let Some(origin) = &origin {
                        self.taint.insert(name.clone(), origin.clone());
                    }
                    if let Some(binding) = &stored {
                        self.closures
                            .insert(name.clone(), binding.clone());
                    }
                }
                Ok(())
            }
            StmtKind::Assign(target, op, e) => {
                let binding = self.binding_of(e);
                let identity = if self.mode == RaceMode::Body {
                    self.identity_of_expr(e)
                } else {
                    None
                };
                self.expr_bindable(e)?;
                self.expr_target(target)?;
                let Some(path) = Self::path_of(target) else {
                    return Ok(());
                };
                let root = path.split('.').next().unwrap_or("").to_string();
                if path == root && self.bound.iter().any(|b| b == &root) {
                    if self.mode == RaceMode::Body {
                        let old = self
                            .taint
                            .get(&root)
                            .cloned()
                            .unwrap_or_else(|| root.clone());
                        if op.is_some() {
                            // Compound assignment reads and
                            // writes the variable cell itself.
                            if self.live.contains_key(&old) {
                                return self
                                    .report_live(stmt.pos, &old);
                            }
                            self.store_container(&root, e);
                            self.store_append_bindings(&root, e);
                            return Ok(());
                        }
                        // Plain rebinding writes the cell: it
                        // races with a spawn/async reader of
                        // the variable, but not with a channel
                        // receiver holding the old value.
                        if self.live.get(&old).is_some_and(|kind| {
                            kind != "sent"
                        }) {
                            return self.report_live(stmt.pos, &old);
                        }
                        self.taint.retain(|p, _| {
                            p != &root
                                && !p.starts_with(&format!("{root}."))
                        });
                        self.closures.retain(|p, _| {
                            p != &root
                                && !p.starts_with(&format!("{root}."))
                        });
                        self.next_id += 1;
                        let fresh = format!("{root}#{}", self.next_id);
                        self.taint.insert(root.clone(), fresh.clone());
                        if let Some(identity) = identity {
                            self.taint.insert(root.clone(), identity);
                        }
                        self.copy_subtaint(e, &root);
                        self.copy_subclosures(e, &root);
                        if let Some(ty) = self.type_guess(e) {
                            self.types.insert(root.clone(), ty);
                        }
                        if matches!(
                            self.types.get(&root),
                            Some(Type::Func(..))
                        ) {
                            self.store_binding(&root, binding);
                        }
                        self.store_container(&root, e);
                        self.store_append_bindings(&root, e);
                        let identity = self
                            .taint
                            .get(&root)
                            .cloned()
                            .unwrap_or(fresh);
                        self.take_pending_holds(&identity);
                        return Ok(());
                    }
                    // Rebinding a local: the old alias is dropped,
                    // the new value may alias shared state again.
                    self.taint.retain(|p, _| {
                        p != &root && !p.starts_with(&format!("{root}."))
                    });
                    if let Some(origin) = self.taint_of_expr(e) {
                        self.taint.insert(root.clone(), origin);
                        self.copy_subtaint(e, &root);
                    }
                    self.copy_subclosures(e, &root);
                    if let Some(ty) = self.type_guess(e) {
                        self.types.insert(root.clone(), ty);
                    }
                    if matches!(self.types.get(&root), Some(Type::Func(..)))
                        || self.closures.contains_key(&root)
                    {
                        self.store_binding(&root, binding);
                    }
                    self.store_container(&root, e);
                    self.store_append_bindings(&root, e);
                    return Ok(());
                }
                if self.mode == RaceMode::Body {
                    self.check_write_path(stmt.pos, &path)?;
                } else if let Some(origin) = self.taint_of_path(&path) {
                    return self.report(stmt.pos, &origin);
                }
                // Storing shared state or a handler into a
                // container makes that field/entry an alias
                // of it, tracked by path.
                self.store_value(&path, e);
                if self.mode != RaceMode::Body {
                    if let Some(origin) = self.taint_of_expr(e) {
                        self.taint.insert(path, origin);
                    }
                }
                Ok(())
            }
            StmtKind::If(cond, yes, no) => {
                self.expr(cond)?;
                if self.mode != RaceMode::Body {
                    self.block(yes)?;
                    return self.block(no);
                }
                let before = self.snapshot();
                let yes_state = self.branch_block(&before, yes)?;
                let no_state = self.branch_block(&before, no)?;
                self.restore(&before);
                self.merge(yes_state);
                self.merge(no_state);
                Ok(())
            }
            StmtKind::While(cond, body) => {
                // Two passes in body mode: a write before the
                // spawn/send in the body races with the
                // previous iteration's worker/receiver.
                let passes = if self.mode == RaceMode::Body
                    && self.loop_depth < 2
                {
                    2
                } else {
                    1
                };
                self.loop_depth += 1;
                let mut result = Ok(());
                for _ in 0..passes {
                    result = self.expr(cond)
                        .and_then(|()| self.block(body));
                    if result.is_err() {
                        break;
                    }
                }
                self.loop_depth -= 1;
                result
            }
            StmtKind::For(name, source, body) => {
                self.expr(source)?;
                let origin = if self.mode == RaceMode::Body {
                    self.identity_of_expr(source)
                } else {
                    self.taint_of_expr(source)
                };
                let passes = if self.mode == RaceMode::Body
                    && self.loop_depth < 2
                {
                    2
                } else {
                    1
                };
                self.loop_depth += 1;
                let mut result = Ok(());
                for _ in 0..passes {
                    let mark = self.scope_mark();
                    self.bind(name, None);
                    if let Some(origin) = &origin {
                        self.taint
                            .insert(name.clone(), origin.clone());
                    }
                    result = self.block_inner(body);
                    self.scope_restore(mark);
                    if result.is_err() {
                        break;
                    }
                }
                self.loop_depth -= 1;
                result
            }
            StmtKind::ForPair(first, second, source, body) => {
                self.expr(source)?;
                let origin = if self.mode == RaceMode::Body {
                    self.identity_of_expr(source)
                } else {
                    self.taint_of_expr(source)
                };
                let passes = if self.mode == RaceMode::Body
                    && self.loop_depth < 2
                {
                    2
                } else {
                    1
                };
                self.loop_depth += 1;
                let mut result = Ok(());
                for _ in 0..passes {
                    let mark = self.scope_mark();
                    self.bind(first, Some(Type::Int));
                    self.bind(second, None);
                    if let Some(origin) = &origin {
                        self.taint
                            .insert(second.clone(), origin.clone());
                    }
                    result = self.block_inner(body);
                    self.scope_restore(mark);
                    if result.is_err() {
                        break;
                    }
                }
                self.loop_depth -= 1;
                result
            }
            StmtKind::Match(subject, cases, otherwise) => {
                self.expr(subject)?;
                let origin = if self.mode == RaceMode::Body {
                    self.identity_of_expr(subject)
                } else {
                    self.taint_of_expr(subject)
                };
                if self.mode != RaceMode::Body {
                    for (pattern, body) in cases {
                        if let Some((_, name, _)) = match_binding(pattern) {
                            let mark = self.scope_mark();
                            self.bind(name, None);
                            if let Some(origin) = &origin {
                                self.taint.insert(name.to_string(), origin.clone());
                            }
                            let result = self.block_inner(body);
                            self.scope_restore(mark);
                            result?;
                        } else {
                            self.expr(pattern)?;
                            self.block(body)?;
                        }
                    }
                    return self.block(otherwise);
                }
                let before = self.snapshot();
                let mut states = Vec::new();
                for (pattern, body) in cases {
                    self.restore(&before);
                    if let Some((_, name, _)) = match_binding(pattern) {
                        let mark = self.scope_mark();
                        self.bind(name, None);
                        if let Some(origin) = &origin {
                            self.taint.insert(name.to_string(), origin.clone());
                        }
                        let result = self.block_inner(body);
                        self.scope_restore(mark);
                        result?;
                    } else {
                        self.expr(pattern)?;
                        self.block(body)?;
                    }
                    states.push(self.snapshot());
                }
                states.push(self.branch_block(&before, otherwise)?);
                self.restore(&before);
                for state in states {
                    self.merge(state);
                }
                Ok(())
            }
            StmtKind::IfLet(name, source, yes, no, _) => {
                self.expr(source)?;
                let origin = if self.mode == RaceMode::Body {
                    self.identity_of_expr(source)
                } else {
                    self.taint_of_expr(source)
                };
                if self.mode != RaceMode::Body {
                    let mark = self.scope_mark();
                    self.bind(name, None);
                    if let Some(origin) = origin {
                        self.taint.insert(name.clone(), origin);
                    }
                    let result = self.block_inner(yes);
                    self.scope_restore(mark);
                    result?;
                    return self.block(no);
                }
                let before = self.snapshot();
                let mark = self.scope_mark();
                self.bind(name, None);
                if let Some(origin) = origin {
                    self.taint.insert(name.clone(), origin);
                }
                let result = self.block_inner(yes);
                self.scope_restore(mark);
                result?;
                let yes_state = self.snapshot();
                let no_state = self.branch_block(&before, no)?;
                self.restore(&before);
                self.merge(yes_state);
                self.merge(no_state);
                Ok(())
            }
            StmtKind::Return(Some(e)) => {
                if self.mode == RaceMode::Spawn {
                    // Returning a closure hands it to the caller
                    // thread; spawn of it is checked there.
                    self.expr_bindable(e)
                } else {
                    self.expr(e)
                }
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => Ok(()),
            StmtKind::Expr(e) | StmtKind::Throw(e) => self.expr(e),
            StmtKind::TryCatch(body, name, ty, catch_body, finally_body) => {
                if self.mode != RaceMode::Body {
                    self.block(body)?;
                    let mark = self.scope_mark();
                    self.bind(name, ty.clone());
                    let result = self.block_inner(catch_body);
                    self.scope_restore(mark);
                    result?;
                    return self.block(finally_body);
                }
                let before = self.snapshot();
                self.block(body)?;
                let try_state = self.snapshot();
                self.restore(&before);
                let mark = self.scope_mark();
                self.bind(name, ty.clone());
                let result = self.block_inner(catch_body);
                self.scope_restore(mark);
                result?;
                let catch_state = self.snapshot();
                self.restore(&before);
                self.merge(try_state);
                self.merge(catch_state);
                self.block(finally_body)
            }
            StmtKind::Provide(_, body) => self.block(body),
        }
    }

    fn copy_subtaint(&mut self, e: &Expr, name: &str) {
        let Some(path) = Self::path_of(e) else {
            return;
        };
        let prefix = format!("{path}.");
        let extra: Vec<(String, String)> = self
            .taint
            .iter()
            .filter(|(p, _)| p.starts_with(&prefix))
            .map(|(p, o)| (format!("{name}{}", &p[path.len()..]), o.clone()))
            .collect();
        for (p, o) in extra {
            self.taint.insert(p, o);
        }
    }

    fn copy_subclosures(&mut self, e: &Expr, name: &str) {
        let Some(path) = Self::path_of(e) else {
            return;
        };
        let prefix = format!("{path}.");
        let extra: Vec<(String, Vec<Option<String>>)> = self
            .closures
            .iter()
            .filter(|(p, _)| p.starts_with(&prefix))
            .map(|(p, b)| {
                (format!("{name}{}", &p[path.len()..]), b.clone())
            })
            .collect();
        for (p, b) in extra {
            self.store_binding(&p, b);
        }
    }

    /// Walk an expression in a position where a lambda or
    /// function value is merely bound or returned, not yet run.
    fn expr_bindable(&mut self, e: &Expr) -> Result<(), Error> {
        match &e.kind {
            ExprKind::Var(name) if name.starts_with("__lambda_") => Ok(()),
            ExprKind::Var(name)
                if self.closures.contains_key(name)
                    || matches!(self.types.get(name), Some(Type::Func(..))) =>
            {
                self.check_read(e.pos, e)
            }
            _ => self.expr(e),
        }
    }

    fn expr_target(&mut self, target: &Expr) -> Result<(), Error> {
        // Index expressions along a long field/index target
        // chain, innermost first, without recursing per link.
        let mut indexes: Vec<&Expr> = Vec::new();
        let mut cur = target;
        loop {
            match &cur.kind {
                ExprKind::Index(inner, index) => {
                    indexes.push(index);
                    cur = inner;
                }
                ExprKind::Field(inner, _) | ExprKind::OptField(inner, _) => {
                    cur = inner;
                }
                _ => break,
            }
        }
        for index in indexes.into_iter().rev() {
            self.expr(index)?;
        }
        Ok(())
    }

    fn await_join(&mut self, inner: &Expr) {
        if self.mode != RaceMode::Body {
            return;
        }
        // await spawn(...) / await async_call(): the pending
        // identities are joined immediately.
        let mut joined = std::mem::take(&mut self.pending);
        if let Some(path) = Self::path_of(inner) {
            let identity = self
                .taint_of_path(&path)
                .unwrap_or_else(|| {
                    path.split('.').next().unwrap_or("").to_string()
                });
            if let Some(held) = self.holds.remove(&identity) {
                joined.extend(held);
            }
        }
        for identity in joined {
            let still_held = self
                .holds
                .values()
                .any(|held| held.contains(&identity));
            if !still_held
                && self.live.get(&identity).map(String::as_str)
                    != Some("sent")
            {
                self.live.remove(&identity);
            }
        }
    }

    fn expr(&mut self, e: &Expr) -> Result<(), Error> {
        if self.chain_visited.contains(&e.pos) {
            return Ok(());
        }
        if self.chain_level {
            self.chain_level = false;
            return self.expr_inner(e);
        }
        if let Some((levels, operands)) = coalesce_chain(e) {
            if levels.len() >= CHAIN_FOLD_MIN {
                // The binary arm only walks both sides, so a
                // long ?? chain walks its operands in order
                // instead of recursing down the right spine.
                for operand in operands {
                    self.expr(operand)?;
                }
                return Ok(());
            }
        }
        let (levels, bottom) = chain_spine(e);
        if levels.len() < CHAIN_FOLD_MIN {
            return self.expr_inner(e);
        }
        // Fold a long flat chain bottom-up: walk the bottom
        // operand, mark it visited, then run the ordinary arm
        // for one level at a time. Each arm's walk of its left
        // operand hits the visited mark instead of recursing
        // down the whole chain; right operands and arguments
        // are nested contexts and fold their own chains.
        let result = (|| {
            // A value-call callee that is a plain name is not
            // read by the CallExpr arm (it escapes instead),
            // so the bottom name is not walked either.
            let skip_bottom = matches!(levels[0].kind, ExprKind::CallExpr(..))
                && matches!(bottom.kind, ExprKind::Var(_));
            if !skip_bottom {
                self.expr(bottom)?;
            }
            self.chain_visited.insert(bottom.pos);
            for level in &levels {
                self.chain_level = true;
                let walked = self.expr(level);
                self.chain_level = false;
                walked?;
                self.chain_visited.insert(level.pos);
            }
            Ok(())
        })();
        self.chain_visited.remove(&bottom.pos);
        for level in &levels {
            self.chain_visited.remove(&level.pos);
        }
        result
    }

    fn expr_inner(&mut self, e: &Expr) -> Result<(), Error> {
        match &e.kind {
            ExprKind::Var(name) if name.starts_with("__lambda_") => {
                // A lambda value escaping into a container, a
                // call, or any other use may run on this thread
                // or another; walk it in this context.
                self.walk_lambda(name, e.pos, None)
            }
            ExprKind::Var(name) => {
                if self.mode == RaceMode::Summary
                    && self.in_spawn > 0
                {
                    if let Some(origin) = self.taint.get(name) {
                        if let Some(index) = origin
                            .strip_prefix('#')
                            .and_then(|n| n.parse::<usize>().ok())
                        {
                            self.marked_escaped.insert(index);
                        }
                    }
                }
                self.check_read(e.pos, e)
            }
            ExprKind::Call(name, args) => self.call(e.pos, name, args),
            ExprKind::CallExpr(callee, args) => {
                match &callee.kind {
                    ExprKind::Var(name) if name.starts_with("__lambda_") => {
                        for arg in args {
                            self.expr(arg)?;
                        }
                        self.walk_lambda(name, e.pos, Some(args))
                    }
                    ExprKind::Var(name) => {
                        for arg in args {
                            self.expr(arg)?;
                        }
                        self.escape_fn_var(name, e.pos, Some(args))
                    }
                    _ => {
                        // A handler stored in a container, or
                        // any other computed function value:
                        // known bindings are walked like a
                        // closure variable; unknown ones are
                        // rejected inside spawn, and in body
                        // mode while another thread may run.
                        // In summary mode calling a stored
                        // handler alone does not write the
                        // container parameter (a router
                        // dispatching to its handler only
                        // reads it); tainted arguments are
                        // handled by check_call_args below.
                        self.expr(callee)?;
                        for arg in args {
                            self.expr(arg)?;
                        }
                        let known = Self::path_of(callee)
                            .is_some_and(|path| {
                                self.closures.contains_key(&path)
                            });
                        if known {
                            self.escape_fn_expr(
                                callee,
                                e.pos,
                                Some(args),
                            )?;
                        } else if self.mode == RaceMode::Spawn {
                            if let Some(origin) =
                                self.taint_of_expr(callee)
                            {
                                self.report(e.pos, &origin)?;
                            } else {
                                let root = Self::path_of(callee)
                                    .map(|path| {
                                        path.split('.')
                                            .next()
                                            .unwrap_or("handler")
                                            .to_string()
                                    })
                                    .unwrap_or_else(|| {
                                        "handler".to_string()
                                    });
                                self.report_unknown_fn(e.pos, &root)?;
                            }
                        } else if self.mode == RaceMode::Body {
                            let root = Self::path_of(callee)
                                .map(|path| {
                                    path.split('.')
                                        .next()
                                        .unwrap_or("handler")
                                        .to_string()
                                })
                                .unwrap_or_else(|| {
                                    "handler".to_string()
                                });
                            self.report_unknown_fn(e.pos, &root)?;
                        }
                        self.check_call_args(e.pos, None, args, 0)
                    }
                }
            }
            ExprKind::MethodCall(object, method, args, _) => {
                self.method_call(e.pos, object, method, args)
            }
            ExprKind::Comprehension(proj, name, source, pred)
            | ExprKind::Reduce(_, proj, name, source, pred) => {
                self.expr(source)?;
                let origin = if self.mode == RaceMode::Body {
                    self.identity_of_expr(source)
                } else {
                    self.taint_of_expr(source)
                };
                let mark = self.scope_mark();
                self.bind(name, None);
                if let Some(origin) = origin {
                    self.taint.insert(name.clone(), origin);
                }
                let result = (|| {
                    if let Some(pred) = pred {
                        self.expr(pred)?;
                    }
                    self.expr(proj)
                })();
                self.scope_restore(mark);
                result
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Template(items) => {
                for item in items {
                    self.expr(item)?;
                }
                Ok(())
            }
            ExprKind::Record(_, fields) => {
                for (_, value) in fields {
                    self.expr(value)?;
                }
                Ok(())
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    self.expr(key)?;
                    self.expr(value)?;
                }
                Ok(())
            }
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
                self.expr(a)?;
                self.expr(b)
            }
            ExprKind::Choose(a, b, c) => {
                self.expr(a)?;
                self.expr(b)?;
                self.expr(c)
            }
            ExprKind::Slice(a, b, c) => {
                self.expr(a)?;
                if let Some(b) = b {
                    self.expr(b)?;
                }
                if let Some(c) = c {
                    self.expr(c)?;
                }
                Ok(())
            }
            ExprKind::Await(inner) => {
                self.expr(inner)?;
                self.await_join(inner);
                Ok(())
            }
            ExprKind::Unary(_, a)
            | ExprKind::Field(a, _)
            | ExprKind::OptField(a, _)
            | ExprKind::Spread(a)
            | ExprKind::Try(a)
            | ExprKind::Move(a)
            | ExprKind::Borrow(a) => self.expr(a),
            _ => Ok(()),
        }
    }

    /// The fn type of a record field named like the called
    /// method, when no method of that name exists on the
    /// record or its parents: h.cb() where cb is a stored
    /// handler. Generic field types are substituted from
    /// the receiver's type arguments.
    fn fn_field_type(
        &self,
        receiver_ty: Option<&Type>,
        method: &str,
    ) -> Option<Type> {
        let ty = receiver_ty?;
        let record = match ty {
            Type::Record(name) => name.as_str(),
            Type::Optional(inner) => match &**inner {
                Type::Record(name) => name.as_str(),
                _ => return None,
            },
            _ => return None,
        };
        let (base, type_args) = match split_mangled(record) {
            Some((base, args)) => (base, args),
            None => (record, Vec::new()),
        };
        let mut current = base;
        let field_ty = loop {
            if self
                .ctx
                .ids
                .contains_key(format!("{current}.{method}").as_str())
            {
                return None;
            }
            let decl = self.ctx.records.get(current)?;
            if let Some((_, field_ty)) =
                decl.fields.iter().find(|(n, _)| n == method)
            {
                break if current == base
                    && decl.type_params.len() == type_args.len()
                    && !type_args.is_empty()
                {
                    let map: HashMap<String, Type> = decl
                        .type_params
                        .iter()
                        .cloned()
                        .zip(type_args.iter().cloned())
                        .collect();
                    subst_type(field_ty, &map)
                } else {
                    field_ty.clone()
                };
            }
            current = decl.parent.as_deref()?;
        };
        match field_ty {
            Type::Func(..) => Some(field_ty),
            _ => None,
        }
    }

    fn method_call(
        &mut self,
        pos: usize,
        object: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<(), Error> {
        let receiver_ty = Self::path_of(object)
            .and_then(|p| self.type_of_path(&p))
            .or_else(|| self.type_guess(object));
        let is_channel = receiver_ty
            .as_ref()
            .is_some_and(|ty| {
                matches!(ty, Type::Record(name)
                    if split_mangled(name).is_some_and(|(base, _)| {
                        base == "Channel"
                    }))
            });
        self.expr(object)?;
        for arg in args {
            self.expr(arg)?;
        }
        // Channel send transfers the value: the receiver may
        // read and write it, and a sent handler may run on
        // the receiving thread.
        if is_channel && method == "send" {
            if let Some(arg) = args.first() {
                let is_fn = matches!(
                    self.type_guess(arg),
                    Some(Type::Func(..))
                ) || Self::path_of(arg).is_some_and(|path| {
                    self.closures.contains_key(&path)
                }) || matches!(&arg.kind, ExprKind::Var(n)
                    if n.starts_with("__lambda_"));
                if is_fn {
                    self.spawned_handler(arg, arg.pos)?;
                } else {
                    if let Some(identity) = self.identity_of_expr(arg)
                    {
                        self.mark_live(&identity, "sent", None);
                    } else if self.mode == RaceMode::Summary {
                        if let Some(origin) = self.taint_of_expr(arg) {
                            self.mark_live(&origin, "sent", None);
                        }
                    }
                    if let Some(path) = Self::path_of(arg) {
                        let root =
                            path.split('.').next().unwrap_or("");
                        self.spawned_stored(root, pos)?;
                    }
                    self.spawned_container_closures(arg, pos)?;
                }
            }
            return Ok(());
        }
        let record_base = match &receiver_ty {
            Some(Type::Record(name)) => split_mangled(name)
                .map(|(base, _)| base.to_string())
                .unwrap_or_else(|| name.clone()),
            _ => String::new(),
        };
        let root = Self::path_of(object)
            .map(|path| {
                path.split('.').next().unwrap_or("").to_string()
            })
            .unwrap_or_default();
        // HTTP router: add stores a handler by path; serve
        // runs stored handlers on server threads (writing a
        // capture is rejected, like spawn); dispatch runs
        // them on this thread.
        if record_base == "HttpRouter" && method == "add" {
            if let Some(handler) = args.last() {
                if !root.is_empty() {
                    let binding = self.binding_of(handler);
                    self.store_binding(&format!("{root}.*"), binding);
                }
            }
            return Ok(());
        }
        if record_base == "HttpRouter" && method == "serve" {
            let paths: Vec<String> = self
                .closures
                .keys()
                .filter(|path| {
                    path.starts_with(&format!("{root}."))
                })
                .cloned()
                .collect();
            for path in paths {
                if let Some(bindings) =
                    self.closures.get(&path).cloned()
                {
                    for binding in bindings {
                        if let Some(fname) = binding {
                            if fname.starts_with("__lambda_") {
                                let var = Expr {
                                    pos,
                                    kind: ExprKind::Var(fname),
                                };
                                self.spawned_handler_kind(
                                    &var, pos, "serve",
                                )?;
                            }
                        }
                    }
                }
            }
            return Ok(());
        }
        if record_base == "HttpRouter" && method == "dispatch" {
            let paths: Vec<String> = self
                .closures
                .keys()
                .filter(|path| {
                    path.starts_with(&format!("{root}."))
                })
                .cloned()
                .collect();
            for path in paths {
                if let Some(bindings) =
                    self.closures.get(&path).cloned()
                {
                    for binding in bindings {
                        if let Some(fname) = binding {
                            if fname.starts_with("__lambda_") {
                                self.walk_lambda(&fname, pos, None)?;
                            }
                        }
                    }
                }
            }
            return Ok(());
        }
        // h.cb(): no method named cb, but a fn-typed field.
        // The ordinary checker rejects the spelling (E217,
        // write (h.cb)() instead), yet inside spawn the
        // stored handler is what would run there, so the
        // race check walks it like jobs[0](): a handler
        // writing a capture is E233 naming that capture,
        // not the holder. A real method wins over a field
        // of the same name, as in the ordinary checker.
        if self.fn_field_type(receiver_ty.as_ref(), method).is_some() {
            let field = Expr {
                pos,
                kind: ExprKind::Field(
                    Box::new(object.clone()),
                    method.to_string(),
                ),
            };
            let known = Self::path_of(&field).is_some_and(|path| {
                self.closures.contains_key(&path)
            });
            if known || self.mode == RaceMode::Summary {
                self.escape_fn_expr(&field, pos, Some(args))?;
            } else if self.mode == RaceMode::Spawn {
                if let Some(origin) = self.taint_of_expr(&field) {
                    self.report(pos, &origin)?;
                } else {
                    let name = if root.is_empty() {
                        "handler"
                    } else {
                        root.as_str()
                    };
                    self.report_unknown_fn(pos, name)?;
                }
            } else {
                let name = if root.is_empty() {
                    "handler"
                } else {
                    root.as_str()
                };
                self.report_unknown_fn(pos, name)?;
            }
            return self.check_call_args(pos, None, args, 0);
        }
        let summary = self.method_summary(receiver_ty.as_ref(), method);
        let origin = self.identity_of_expr(object).or_else(|| {
            if self.mode == RaceMode::Body {
                None
            } else {
                self.taint_of_expr(object)
            }
        });
        if let Some(origin) = &origin {
            let exempt = receiver_ty
                .as_ref()
                .is_some_and(is_channel_or_future);
            if !exempt {
                let writes = summary
                    .as_ref()
                    .map(|s| s.mutated.contains(&0))
                    .unwrap_or(true);
                if writes {
                    if self.mode == RaceMode::Body {
                        if self.live.contains_key(origin) {
                            return self.report_live(pos, origin);
                        }
                    } else {
                        self.report(pos, origin)?;
                    }
                }
                if summary
                    .as_ref()
                    .is_some_and(|s| s.sent.contains(&0))
                {
                    self.mark_live(origin, "sent", None);
                    if !root.is_empty() {
                        self.spawned_stored(&root, pos)?;
                    }
                } else if summary.as_ref().is_some_and(|s| {
                    s.escaped.contains(&0)
                        || s.spawned_calls.contains(&0)
                }) {
                    self.mark_live(origin, "escape", None);
                    if !root.is_empty() {
                        self.spawned_stored(&root, pos)?;
                    }
                }
            }
        }
        self.check_call_args(pos, summary.as_ref(), args, 1)
    }

    fn spawn_call(
        &mut self,
        pos: usize,
        args: &[Expr],
    ) -> Result<(), Error> {
        let Some(arg) = args.first() else {
            return Ok(());
        };
        if self.mode == RaceMode::Spawn {
            // The inner spawn site is checked on its own
            // when the enclosing body is checked.
            return Ok(());
        }
        self.check_read(arg.pos, arg)?;
        for binding in self.binding_of(arg) {
            match binding {
                Some(fname) if fname.starts_with("__lambda_") => {
                    // Captures stay live until the spawn
                    // future is awaited.
                    if let Some(captures) =
                        self.ctx.captures.get(&fname).cloned()
                    {
                        for (capture, ty) in &captures {
                            if is_channel_or_future(ty) {
                                continue;
                            }
                            let identity = self
                                .taint
                                .get(capture)
                                .cloned()
                                .unwrap_or_else(|| capture.clone());
                            self.mark_live(&identity, "spawn", None);
                            self.spawned_capture(
                                capture, pos, "spawn",
                            )?;
                        }
                    }
                    if self.mode == RaceMode::Summary {
                        self.in_spawn += 1;
                        let result =
                            self.walk_lambda(&fname, pos, None);
                        self.in_spawn -= 1;
                        result?;
                    }
                }
                Some(_) => {}
                None => {
                    if self.mode == RaceMode::Summary {
                        self.spawned_handler(arg, arg.pos)?;
                    } else {
                        return Err(race_unknown_error(arg.pos));
                    }
                }
            }
        }
        Ok(())
    }

    fn call(&mut self, pos: usize, name: &str, args: &[Expr]) -> Result<(), Error> {
        let is_local_fn = self.bound.iter().any(|b| b == name)
            || self.taint.contains_key(name)
            || self.closures.contains_key(name);
        if name == "spawn" && !is_local_fn {
            return self.spawn_call(pos, args);
        }
        if is_local_fn
            && !self.ctx.ids.contains_key(name)
            || is_local_fn && self.closures.contains_key(name)
        {
            for arg in args {
                self.expr(arg)?;
            }
            return self.escape_fn_var(name, pos, Some(args));
        }
        // Serving entry points run their handler on server
        // threads: writing a capture is rejected like spawn.
        if (name == "http_serve" || name == "ws_serve")
            && args.len() > 1
        {
            for arg in args {
                self.expr(arg)?;
            }
            self.spawned_handler_kind(&args[1], args[1].pos, "serve")?;
            let summary = self.summary_of(name);
            return self.check_call_args(
                pos,
                summary.as_ref(),
                args,
                0,
            );
        }
        if let Some(summary) = self.summary_of(name) {
            for arg in args {
                self.expr(arg)?;
            }
            self.check_call_args(pos, Some(&summary), args, 0)?;
            // An async function runs on a worker thread:
            // shareable arguments stay live until its future
            // is awaited, and a handler it calls runs there.
            let is_async = self
                .ctx
                .ids
                .get(name)
                .is_some_and(|&i| self.ctx.program[i].is_async);
            if is_async {
                for (i, arg) in args.iter().enumerate() {
                    let is_fn = matches!(
                        self.type_guess(arg),
                        Some(Type::Func(..))
                    ) || Self::path_of(arg).is_some_and(|path| {
                        self.closures.contains_key(&path)
                    }) || matches!(&arg.kind, ExprKind::Var(n)
                        if n.starts_with("__lambda_"));
                    if is_fn && summary.calls.contains(&i) {
                        self.spawned_handler_kind(
                            arg, arg.pos, "async",
                        )?;
                    } else if let Some(identity) =
                        self.identity_of_expr(arg)
                    {
                        self.mark_live(&identity, "async", None);
                        if let Some(path) = Self::path_of(arg) {
                            let root =
                                path.split('.').next().unwrap_or("");
                            self.spawned_stored(root, pos)?;
                        }
                    } else if self.mode == RaceMode::Summary {
                        if let Some(origin) = self.taint_of_expr(arg)
                        {
                            self.mark_live(&origin, "async", None);
                        }
                    }
                }
            }
            return Ok(());
        }
        if builtin(name) || self.ctx.ids.contains_key(name) {
            for arg in args {
                self.expr(arg)?;
            }
            if matches!(
                name,
                "map_del" | "map_clear" | "json_push" | "json_set" | "test_check"
                    | "ptr_write_int" | "ptr_write_byte" | "ptr_write_ptr"
                    | "ptr_write_float"
            ) {
                if let Some(origin) =
                    args.first().and_then(|a| {
                        self.identity_of_expr(a).or_else(|| {
                            if self.mode == RaceMode::Body {
                                None
                            } else {
                                self.taint_of_expr(a)
                            }
                        })
                    })
                {
                    if self.mode == RaceMode::Body {
                        if self.live.contains_key(&origin) {
                            return self.report_live(pos, &origin);
                        }
                    } else {
                        self.report(pos, &origin)?;
                    }
                }
            }
            // A function value passed to a builtin or std
            // function may be called by it.
            return self.check_call_args(
                pos,
                Some(&FnSummary {
                    mutated: Default::default(),
                    calls: (0..args.len()).collect(),
                    ..Default::default()
                }),
                args,
                0,
            );
        }
        // Unknown callee: shared state handed to it escapes.
        for arg in args {
            self.expr(arg)?;
        }
        self.check_call_args(pos, None, args, 0)
    }
}

fn compute_summaries(
    program: &[Function],
    ids: &HashMap<&str, usize>,
    records: &HashMap<&str, &RecordDecl>,
) -> HashMap<String, FnSummary> {
    let no_captures: HashMap<String, Vec<(String, Type)>> = HashMap::new();
    let no_closure_env: HashMap<
        String,
        HashMap<String, Vec<Option<String>>>,
    > = HashMap::new();
    let mut summaries: HashMap<String, FnSummary> = program
        .iter()
        .map(|f| (f.name.clone(), FnSummary::default()))
        .collect();
    for _ in 0..=program.len() {
        let mut changed = false;
        for f in program {
            let ctx = RaceCtx {
                program,
                ids,
                records,
                summaries: &summaries,
                captures: &no_captures,
                closure_env: &no_closure_env,
            };
            let mut walk = RaceWalk::new(&ctx, RaceMode::Summary);
            walk.params =
                f.args.iter().map(|(n, _)| n.clone()).collect();
            for (i, (name, ty)) in f.args.iter().enumerate() {
                let ty = if f.variadic && i + 1 == f.args.len() {
                    Type::Array(Box::new(ty.clone()))
                } else {
                    ty.clone()
                };
                walk.bind(name, Some(ty.clone()));
                if type_may_share(&ty) {
                    walk.taint.insert(name.clone(), format!("#{i}"));
                }
                if matches!(ty, Type::Func(..)) {
                    walk.closures.insert(name.clone(), vec![None]);
                }
            }
            let _ = walk.block(&f.body);
            let marked_mutated = walk.marked_mutated.clone();
            let marked_calls = walk.marked_calls.clone();
            let marked_escaped = walk.marked_escaped.clone();
            let marked_sent = walk.marked_sent.clone();
            let marked_spawned = walk.marked_spawned_calls.clone();
            drop(walk);
            drop(ctx);
            let entry = summaries.entry(f.name.clone()).or_default();
            let before = (
                entry.mutated.len(),
                entry.calls.len(),
                entry.escaped.len(),
                entry.sent.len(),
                entry.spawned_calls.len(),
            );
            entry.mutated.extend(marked_mutated);
            entry.calls.extend(marked_calls);
            entry.escaped.extend(marked_escaped);
            entry.sent.extend(marked_sent);
            entry.spawned_calls.extend(marked_spawned);
            let after = (
                entry.mutated.len(),
                entry.calls.len(),
                entry.escaped.len(),
                entry.sent.len(),
                entry.spawned_calls.len(),
            );
            if after != before {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    summaries
}

/// Whole-body data-race pass: enclosing-thread writes
/// while a spawn/async reader may run, stored handlers
/// later called or spawned, and values used after being
/// sent through a channel. Runs after ordinary body
/// checking, so every program it sees is otherwise valid;
/// generic templates are skipped (their concrete clones
/// are walked), as are std: library bodies.
fn race_body_check(
    program: &[Function],
    ids: &HashMap<&str, usize>,
    records: &HashMap<&str, &RecordDecl>,
    summaries: &HashMap<String, FnSummary>,
    captures: &HashMap<String, Vec<(String, Type)>>,
    closure_env: &HashMap<String, HashMap<String, Vec<Option<String>>>>,
    exempt: &std::collections::HashSet<String>,
) -> Result<(), Error> {
    let ctx = RaceCtx {
        program,
        ids,
        records,
        summaries,
        captures,
        closure_env,
    };
    for f in program {
        if !f.type_params.is_empty() || exempt.contains(&f.name) {
            continue;
        }
        let mut walk = RaceWalk::new(&ctx, RaceMode::Body);
        if let Some(env) = closure_env.get(&f.name) {
            walk.closures = env.clone();
        }
        if let Some(caps) = captures.get(&f.name) {
            for (name, ty) in caps {
                walk.taint.insert(name.clone(), name.clone());
                walk.types.insert(name.clone(), ty.clone());
            }
        }
        for (i, (name, ty)) in f.args.iter().enumerate() {
            let ty = if f.variadic && i + 1 == f.args.len() {
                Type::Array(Box::new(ty.clone()))
            } else {
                ty.clone()
            };
            walk.bind(name, Some(ty.clone()));
            if matches!(ty, Type::Func(..)) {
                walk.closures.insert(name.clone(), vec![None]);
            }
        }
        walk.block(&f.body)?;
    }
    Ok(())
}

// Visit calls inside arguments, conditions and nested blocks as well as direct calls.
fn calls(stmts: &[Stmt], visit: &mut impl FnMut(&str)) {
    fn expr(e: &Expr, visit: &mut impl FnMut(&str)) {
        // Explicit stack, same visit order as the recursive
        // walk (comprehension: source, predicate, projection).
        let mut stack: Vec<&Expr> = vec![e];
        while let Some(node) = stack.pop() {
            match &node.kind {
                ExprKind::Call(name, args) => {
                    visit(name);
                    stack.extend(args.iter().rev());
                }
                ExprKind::MethodCall(object, method, args, _) => {
                    // Record type unknown here: visit ".method" and let
                    // call_order link every record method with that name.
                    visit(&format!(".{method}"));
                    stack.extend(args.iter().rev());
                    stack.push(object);
                }
                ExprKind::Comprehension(projection, _, source, predicate)
                | ExprKind::Reduce(_, projection, _, source, predicate) => {
                    stack.push(projection);
                    if let Some(test) = predicate {
                        stack.push(test);
                    }
                    stack.push(source);
                }
                ExprKind::Var(name) => visit(name),
                _ => {
                    let mut kids = Vec::new();
                    expr_children(node, &mut kids);
                    stack.extend(kids.into_iter().rev());
                }
            }
        }
    }
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let(_, _, e) | StmtKind::Expr(e) | StmtKind::Return(Some(e))
            | StmtKind::Throw(e)
            | StmtKind::LetPattern(_, _, e) => expr(e, visit),
            StmtKind::TryCatch(body, _, _, catch_body, finally_body) => {
                calls(body, visit);
                calls(catch_body, visit);
                calls(finally_body, visit);
            }
            StmtKind::Provide(_, body) => calls(body, visit),
            StmtKind::Assign(target, _, e) => { expr(target, visit); expr(e, visit); }
            StmtKind::If(cond, yes, no) | StmtKind::IfLet(_, cond, yes, no, _) => {
                expr(cond, visit); calls(yes, visit); calls(no, visit);
            }
            StmtKind::While(e, body) | StmtKind::For(_, e, body)
            | StmtKind::ForPair(_, _, e, body) => { expr(e, visit); calls(body, visit); }
            StmtKind::Match(subject, cases, otherwise) => {
                expr(subject, visit);
                for (pattern, body) in cases { expr(pattern, visit); calls(body, visit); }
                calls(otherwise, visit);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

// Postorder puts callees before callers. The reverse walk groups mutually
// recursive functions, even if some of them already have annotations.
fn call_order(program: &[Function], ids: &HashMap<&str, usize>) -> Result<Vec<usize>, Error> {
    fn walk(root: usize, edges: &[Vec<usize>], seen: &mut [bool], out: &mut Vec<usize>) {
        let mut stack = vec![(root, false)];
        while let Some((i, leaving)) = stack.pop() {
            if leaving {
                out.push(i);
            } else if !seen[i] {
                seen[i] = true;
                stack.push((i, true));
                stack.extend(edges[i].iter().rev().map(|&j| (j, false)));
            }
        }
    }

    let n = program.len();
    let mut forward = vec![vec![]; n];
    let mut reverse = vec![vec![]; n];
    for (i, f) in program.iter().enumerate() {
        calls(&f.body, &mut |name| {
            if let Some(method) = name.strip_prefix('.') {
                for (candidate, &j) in ids.iter() {
                    if candidate.rsplit('.').next() == Some(method) && candidate.contains('.') {
                        forward[i].push(j);
                        reverse[j].push(i);
                    }
                }
            } else if let Some(&j) = ids.get(name) {
                forward[i].push(j);
                reverse[j].push(i);
            }
        });
    }
    let mut seen = vec![false; n];
    let mut order = Vec::with_capacity(n);
    for i in 0..n {
        if !seen[i] {
            walk(i, &forward, &mut seen, &mut order);
        }
    }
    seen.fill(false);
    let mut group = Vec::new();
    for &i in order.iter().rev() {
        if seen[i] {
            continue;
        }
        group.clear();
        walk(i, &reverse, &mut seen, &mut group);
        if group.len() > 1 || forward[i].contains(&i) {
            for &j in &group {
                let f = &program[j];
                if f.ret.is_none() {
                    return Err(Error::new(
                        f.pos,
                        "E208",
                        format!("recursive function '{}' needs a return type", f.name),
                    ));
                }
            }
        }
    }
    Ok(order)
}

fn binary_type(op: &str, a: &Type, b: &Type, pos: usize) -> Result<Type, Error> {
    use Type::*;
    match (op, a, b) {
        ("+", Str, Str) => Ok(Str),
        ("+", Bytes, Bytes) => Ok(Bytes),
        ("+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>", Int, Int) => Ok(Int),
        ("+" | "-" | "*" | "/" | "%", Float, Float) => Ok(Float),
        ("<" | "<=" | ">" | ">=", Int, Int) | ("<" | "<=" | ">" | ">=", Float, Float) => {
            Ok(Bool)
        }
        // Structural equality for every value type, records and maps too.
        ("==" | "!=", _, _) if a == b => Ok(Bool),
        ("&&" | "||", Bool, Bool) => Ok(Bool),
        _ => Err(Error::new(
            pos,
            "E213",
            format!("cannot apply '{op}' to {a} and {b}"),
        )),
    }
}

fn is_none_expr(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::NoneLit)
        || matches!(&e.kind, ExprKind::Var(name) if name == "none")
}

fn empty_literal(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Map(entries) if entries.is_empty())
        || matches!(&e.kind, ExprKind::Array(items) if items.is_empty())
}

/// Collect `borrow x` and `move x` occurrences in one expression.
/// Lambda bodies are separate functions and are not entered: a borrow
/// inside a lambda does not conflict with a move outside it.
fn collect_borrow_move(
    e: &Expr,
    borrows: &mut Vec<(String, usize)>,
    moves: &mut Vec<(String, usize)>,
) {
    // Explicit stack, same order as the recursive walk
    // (comprehension: source, predicate, projection).
    let mut stack: Vec<&Expr> = vec![e];
    while let Some(node) = stack.pop() {
        match &node.kind {
            ExprKind::Borrow(inner) => {
                if let ExprKind::Var(name) = &inner.kind {
                    borrows.push((name.clone(), node.pos));
                }
                stack.push(inner);
            }
            ExprKind::Move(inner) => {
                if let ExprKind::Var(name) = &inner.kind {
                    moves.push((name.clone(), node.pos));
                }
                stack.push(inner);
            }
            ExprKind::Comprehension(proj, _, source, pred)
            | ExprKind::Reduce(_, proj, _, source, pred) => {
                stack.push(proj);
                if let Some(pred) = pred {
                    stack.push(pred);
                }
                stack.push(source);
            }
            _ => {
                let mut kids = Vec::new();
                expr_children(node, &mut kids);
                stack.extend(kids.into_iter().rev());
            }
        }
    }
}

fn root_var(e: &Expr) -> Option<&str> {
    let mut cur = e;
    loop {
        match &cur.kind {
            ExprKind::Var(name) => return Some(name.as_str()),
            ExprKind::Field(object, _) | ExprKind::Index(object, _) => cur = object,
            _ => return None,
        }
    }
}

/// `borrow x` is a non-moving read that lasts one statement: the
/// same statement may not also move or assign `x`. Only the
/// statement's own expressions count; nested blocks are separate
/// statements, so a borrow in a condition and a move in its branch
/// do not conflict. This is a simple syntactic check, not a
/// lifetime: the borrowed value itself is an ordinary value.
/// Every local in the same alias group as `name`, itself first.
fn alias_group(aliases: &[(String, String)], name: &str) -> Vec<String> {
    let mut group = vec![name.to_string()];
    let mut i = 0;
    while i < group.len() {
        for (a, b) in aliases {
            let other = if a == &group[i] {
                Some(b)
            } else if b == &group[i] {
                Some(a)
            } else {
                None
            };
            if let Some(other) = other {
                if !group.contains(other) {
                    group.push(other.clone());
                }
            }
        }
        i += 1;
    }
    group
}

/// Copy types: `move` on them transfers nothing, so they
/// never join an alias group either.
fn is_copy_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Int | Type::Float | Type::Bool | Type::Str | Type::Bytes | Type::Enum(_)
    )
}

/// The local a plain alias binding reads: `let b = a`,
/// `let b = borrow a`, or a field/index read rooted at a
/// local (`let b = box.items`, `let b = rows[0]`,
/// `let b = m["k"]`): the bound value lives inside the
/// root, so the two share ownership and moving either
/// moves both. `move a` is a transfer, not an alias, and
/// a call result roots nowhere.
fn alias_source_of(e: &Expr) -> Option<&str> {
    let mut cur = e;
    loop {
        match &cur.kind {
            ExprKind::Var(name) => return Some(name),
            ExprKind::Borrow(inner)
            | ExprKind::Field(inner, _)
            | ExprKind::OptField(inner, _)
            | ExprKind::Index(inner, _) => cur = inner,
            _ => return None,
        }
    }
}

fn borrow_conflict(stmt: &Stmt, aliases: &[(String, String)]) -> Result<(), Error> {
    let mut borrows = Vec::new();
    let mut moves = Vec::new();
    let mut assigned: Option<&str> = None;
    match &stmt.kind {
        StmtKind::Let(_, _, e)
        | StmtKind::Expr(e)
        | StmtKind::Throw(e)
        | StmtKind::LetPattern(_, _, e)
        | StmtKind::If(e, _, _)
        | StmtKind::While(e, _)
        | StmtKind::For(_, e, _)
        | StmtKind::ForPair(_, _, e, _)
        | StmtKind::Match(e, _, _)
        | StmtKind::IfLet(_, e, _, _, _) => collect_borrow_move(e, &mut borrows, &mut moves),
        StmtKind::Return(Some(e)) => collect_borrow_move(e, &mut borrows, &mut moves),
        StmtKind::Assign(target, _, e) => {
            collect_borrow_move(target, &mut borrows, &mut moves);
            collect_borrow_move(e, &mut borrows, &mut moves);
            assigned = root_var(target);
        }
        StmtKind::Return(None)
        | StmtKind::Break
        | StmtKind::Continue
        | StmtKind::TryCatch(..)
        | StmtKind::Provide(..) => {}
    }
    for (name, pos) in &borrows {
        let group = alias_group(aliases, name);
        if moves.iter().any(|(moved, _)| group.contains(moved)) {
            return Err(Error::new(
                *pos,
                "E232",
                format!(
                    "'{name}' is borrowed and moved in the same statement; split it into two statements"
                ),
            ));
        }
        if assigned.is_some_and(|target| group.iter().any(|g| g == target)) {
            return Err(Error::new(
                *pos,
                "E232",
                format!(
                    "'{name}' is borrowed and assigned in the same statement; split it into two statements"
                ),
            ));
        }
    }
    Ok(())
}

/// Ownership state at a program point: (definitely moved, maybe moved).
/// A plain use errors only on the definite set, so a variable moved in
/// one branch but not another stays usable after the branch; the maybe
/// set exists so loops can reject a move that a later iteration, a
/// `continue`, or a `break` would observe without a reassignment.
type MovedState = (
    std::collections::HashSet<String>,
    std::collections::HashSet<String>,
    Vec<(String, String)>,
);

struct Body<'a, 'b> {
    program: &'a [Function],
    ids: &'b HashMap<&'a str, usize>,
    records: &'b HashMap<&'a str, &'a RecordDecl>,
    enums: &'b HashMap<&'a str, &'a EnumDecl>,
    signatures: &'b HashMap<String, Vec<Type>>,
    consts: &'b HashMap<String, ConstValue>,
    externs: &'b HashMap<&'a str, &'a ExternDecl>,
    types: &'b mut Types,
    locals: HashMap<String, Type>,
    loop_depth: usize,
    ret: Option<Type>,
    current_fn: &'a str,
    /// Declared needs, normalized, `pure` dropped.
    declared: Vec<String>,
    /// Whether any needs clause was written at all.
    has_declared: bool,
    strict: bool,
    options: &'b CheckOptions,
    exempt: bool,
    inferred: &'b HashMap<String, Vec<String>>,
    /// Effects used outside a `provide`, in first-use order.
    used_effects: Vec<String>,
    provided: Vec<String>,
    moved: std::collections::HashSet<String>,
    maybe_moved: std::collections::HashSet<String>,
    /// Alias pairs between locals (`let b = a`, `b = a`,
    /// `let b = box.items`, `box.items = a`): moving one
    /// member of an alias group moves the whole group.
    aliases: Vec<(String, String)>,
    /// Moved states at `break` / `continue` points, one frame per loop.
    break_stack: Vec<Vec<MovedState>>,
    continue_stack: Vec<Vec<MovedState>>,
    /// Moved states at explicit `throw` points, one frame per `try`.
    throw_stack: Vec<Vec<MovedState>>,
    /// Function values a local may hold, for the spawn
    /// data-race check (None = unknown origin).
    closure_vars: HashMap<String, Vec<Option<String>>>,
    summaries: &'b HashMap<String, FnSummary>,
    /// Flat-chain fold: types of spine levels already checked,
    /// by node position, so one level at a time can run the
    /// ordinary arm without re-checking the chain below it.
    chain_types: HashMap<usize, Type>,
    chain_level: bool,
}

impl<'a> Body<'a, '_> {

    // Subtype/interface-aware expectation. Records a conversion for
    // the emitter when a record value flows into a parent-record or
    // interface slot.
    fn compatible(&self, want: &Type, got: &Type) -> bool {
        if want == got {
            return true;
        }
        match (want, got) {
            (Type::Record(w), Type::Record(g)) => {
                let Some(want_decl) = self.records.get(w.as_str()) else {
                    return false;
                };
                if want_decl.is_interface {
                    let Some(got_decl) = self.records.get(g.as_str()) else {
                        return false;
                    };
                    return !got_decl.is_interface
                        && want_decl
                            .methods
                            .iter()
                            .all(|m| got_decl.methods.contains(m));
                }
                let mut current = g.as_str();
                loop {
                    let Some(decl) = self.records.get(current) else {
                        return false;
                    };
                    match &decl.parent {
                        Some(parent) if parent == w => return true,
                        Some(parent) => current = parent.as_str(),
                        None => return false,
                    }
                }
            }
            (Type::Optional(w), Type::Optional(g)) => self.compatible(w, g),
            _ => false,
        }
    }

    fn expect(
        &mut self,
        pos: usize,
        context: &str,
        want: &Type,
        got: Type,
    ) -> Result<(), Error> {
        if self.compatible(want, &got) {
            if want != &got {
                self.types.coerce.insert(
                    (self.current_fn.to_string(), pos),
                    (got.clone(), want.clone()),
                );
            }
            return Ok(());
        }
        Err(Error::new(
            pos,
            "E211",
            format!("{context}: expected {want}, got {got}"),
        ))
    }

    /// Match exhaustiveness, mirrored by the self-hosted checker
    /// (selfhost/checker/check-borrow-conflict.gw): an else arm
    /// with a body covers everything (the AST cannot tell an
    /// empty else from no else, so an empty else covers nothing
    /// in either checker); enum, bool, optional, and result
    /// subjects must cover every variant, literal, or
    /// constructor with a literal or binding case; any other
    /// subject needs the else arm, because equality cases
    /// cannot cover every value. A variable or const case never
    /// counts as coverage: it compares against one runtime
    /// value. Returns the error message when the match can fall
    /// through unmatched, or None when it is exhaustive (or the
    /// subject type is unknown here, e.g. a type parameter the
    /// instantiation has not substituted).
    fn match_missing(
        &self,
        subject_ty: &Type,
        cases: &[(Expr, Vec<Stmt>)],
        otherwise: &[Stmt],
    ) -> Option<String> {
        if !otherwise.is_empty() {
            return None;
        }
        let binding = |kind: &str| {
            cases.iter().any(|(pattern, _)| {
                matches!(match_binding(pattern),
                    Some((found, _, _)) if found == kind)
            })
        };
        let missing: Vec<String> = match subject_ty {
            Type::Enum(name) => {
                let decl = self.enums.get(name.as_str())?;
                decl.variants
                    .iter()
                    .filter(|variant| {
                        !cases.iter().any(|(pattern, _)| {
                            matches!(&pattern.kind,
                                ExprKind::Field(object, field)
                                if field == *variant
                                    && matches!(&object.kind,
                                        ExprKind::Var(base)
                                        if base == name))
                        })
                    })
                    .map(|variant| format!("{name}.{variant}"))
                    .collect()
            }
            Type::Bool => [true, false]
                .iter()
                .filter(|want| {
                    !cases.iter().any(|(pattern, _)| {
                        matches!(&pattern.kind,
                            ExprKind::Bool(got) if got == *want)
                    })
                })
                .map(|want| want.to_string())
                .collect(),
            Type::Optional(_) => {
                let mut missing = Vec::new();
                if !binding("some") {
                    missing.push("some(...)".to_string());
                }
                let none_covered = !self.locals.contains_key("none")
                    && !self.consts.contains_key("none")
                    && cases.iter().any(|(pattern, _)| {
                        matches!(&pattern.kind, ExprKind::NoneLit)
                            || matches!(&pattern.kind,
                                ExprKind::Var(name) if name == "none")
                    });
                if !none_covered {
                    missing.push("none".to_string());
                }
                missing
            }
            Type::Result(..) => {
                let mut missing = Vec::new();
                if !binding("ok") {
                    missing.push("ok(...)".to_string());
                }
                if !binding("err") {
                    missing.push("err(...)".to_string());
                }
                missing
            }
            Type::Record(name)
                if !self.records.contains_key(name.as_str()) =>
            {
                return None;
            }
            _ => {
                return Some(
                    "match is not exhaustive: cases cannot cover \
                     every value; add an else arm with a body"
                        .to_string(),
                );
            }
        };
        if missing.is_empty() {
            None
        } else {
            Some(format!(
                "match is not exhaustive: missing {}; add the \
                 missing cases or an else arm with a body",
                missing.join(", ")
            ))
        }
    }

    fn bind(&mut self, name: &'a str, ty: Type, pos: usize) -> Result<(), Error> {
        // `_` is a true discard: it binds nothing, so it may be
        // reused in any binding position (let, parameter, for,
        // pattern, catch, comprehension) and reading it afterwards
        // is an unknown-variable error, not a use of the value.
        if name == "_" {
            return Ok(());
        }
        if self.locals.contains_key(name)
            || self.ids.contains_key(name)
            || self.records.contains_key(name)
            || self.enums.contains_key(name)
            || self.consts.contains_key(name)
            || self.externs.contains_key(name)
            || core_builtin(name)
        {
            return Err(Error::new(
                pos,
                "E204",
                format!("name '{name}' already in use"),
            ));
        }
        self.locals.insert(name.to_string(), ty);
        self.closure_vars.retain(|path, _| {
            path != name && !path.starts_with(&format!("{name}."))
        });
        self.moved.remove(name);
        self.maybe_moved.remove(name);
        self.clear_alias(name);
        Ok(())
    }

    fn clear_alias(&mut self, name: &str) {
        self.aliases.retain(|(a, b)| a != name && b != name);
    }

    fn add_alias(&mut self, a: &str, b: &str) {
        if a != b
            && !self
                .aliases
                .iter()
                .any(|(x, y)| (x == a && y == b) || (x == b && y == a))
        {
            self.aliases.push((a.to_string(), b.to_string()));
        }
    }

    fn snapshot_moved(&self) -> MovedState {
        (
            self.moved.clone(),
            self.maybe_moved.clone(),
            self.aliases.clone(),
        )
    }

    fn restore_moved(&mut self, state: MovedState) {
        self.moved = state.0;
        self.maybe_moved = state.1;
        self.aliases = state.2;
    }

    /// Merge alternative branches. Only branches that fall through
    /// count: a variable moved inside the branches is definitely
    /// moved afterwards only when every fall-through branch moved
    /// it, and a variable already moved before the branches stays
    /// moved unless every fall-through branch revived it. Maybe
    /// moved is the union over fall-through paths. `implicit` is
    /// the path where no branch runs (a missing `else` / match
    /// default). When every branch diverges the merged state only
    /// feeds `finally`, so it merges all branches the same way.
    fn merge_moved(
        &mut self,
        before: &MovedState,
        branches: Vec<(MovedState, bool)>,
        implicit: Option<MovedState>,
    ) {
        let mut fall: Vec<&MovedState> = branches
            .iter()
            .filter(|(_, diverges)| !diverges)
            .map(|(state, _)| state)
            .collect();
        if let Some(state) = &implicit {
            fall.push(state);
        }
        let paths: Vec<&MovedState> = if fall.is_empty() {
            branches.iter().map(|(state, _)| state).collect()
        } else {
            fall
        };
        let mut definite: Option<std::collections::HashSet<String>> = None;
        let mut moved_somewhere = std::collections::HashSet::new();
        let mut maybe = std::collections::HashSet::new();
        for state in paths {
            definite = Some(match definite {
                None => state.0.clone(),
                Some(acc) => acc.intersection(&state.0).cloned().collect(),
            });
            moved_somewhere.extend(state.0.iter().cloned());
            maybe.extend(state.1.iter().cloned());
        }
        let mut moved = definite.unwrap_or_default();
        // Already moved before the branches and still moved on at
        // least one fall-through path: not revived everywhere.
        moved.extend(before.0.intersection(&moved_somewhere).cloned());
        self.moved = moved;
        self.maybe_moved = maybe;
        // Aliases merge as may-alias: a pair formed on any
        // fall-through path counts afterwards, so a later move
        // through either name is still caught.
        let mut aliases: Vec<(String, String)> = Vec::new();
        // Recompute the path list: `paths` was consumed above.
        let mut fall: Vec<&MovedState> = branches
            .iter()
            .filter(|(_, diverges)| !diverges)
            .map(|(state, _)| state)
            .collect();
        if let Some(state) = &implicit {
            fall.push(state);
        }
        let paths: Vec<&MovedState> = if fall.is_empty() {
            branches.iter().map(|(state, _)| state).collect()
        } else {
            fall
        };
        for state in paths {
            for pair in &state.2 {
                if !aliases.contains(pair) {
                    aliases.push(pair.clone());
                }
            }
        }
        self.aliases = aliases;
    }

    /// A local leaving scope takes its ownership state with it, so a
    /// later binding of the same name starts alive.
    fn expire(&mut self, name: &str) {
        self.locals.remove(name);
        self.closure_vars.retain(|path, _| {
            path != name && !path.starts_with(&format!("{name}."))
        });
        self.moved.remove(name);
        self.maybe_moved.remove(name);
        self.clear_alias(name);
    }

    /// Reject a loop whose body can reach the next iteration, a
    /// `continue`, or a `break` with an outer variable newly moved
    /// (definitely or maybe) and not reassigned first. Returning or
    /// throwing out of the loop is exempt: no later iteration and no
    /// code after the loop observes the move. Variables declared in
    /// the body are fresh each iteration and never checked here.
    fn loop_boundary(
        &self,
        pos: usize,
        outer: &std::collections::HashSet<String>,
        base: &MovedState,
        states: &[MovedState],
    ) -> Result<(), Error> {
        let mut gained: Vec<&str> = Vec::new();
        for state in states {
            for name in state.0.difference(&base.0).chain(state.1.difference(&base.1)) {
                if outer.contains(name) && !gained.contains(&name.as_str()) {
                    gained.push(name.as_str());
                }
            }
        }
        gained.sort_unstable();
        if let Some(name) = gained.first() {
            return Err(Error::new(
                pos,
                "E231",
                format!(
                    "'{name}' is moved inside a loop and not reassigned before the next iteration or the loop exit; assign a new value to '{name}' in the loop body"
                ),
            ));
        }
        Ok(())
    }

    fn local(&self, name: &str, pos: usize) -> Result<Type, Error> {
        if let Some(ty) = self.locals.get(name) {
            return Ok(ty.clone());
        }
        if let Some(value) = self.consts.get(name) {
            return Ok(value.ty());
        }
        Err(Error::new(
            pos,
            "E205",
            format!("unknown variable '{name}'"),
        ))
    }

    // Both loop forms evaluate their source outside the iteration
    // variable's scope. The source runs once, so a move in it stays
    // moved afterwards; the body runs per element, so it must not
    // leave an outer variable moved (see loop_boundary). The body
    // also reports whether it always diverges (return/throw), which
    // exempts its fall-through state from the boundary check.
    fn iteration<T>(
        &mut self,
        pos: usize,
        name: &'a str,
        source: &'a Expr,
        body: impl FnOnce(&mut Self) -> Result<(T, bool), Error>,
    ) -> Result<T, Error> {
        let item = self.element(source)?;
        let base = self.snapshot_moved();
        let outer: std::collections::HashSet<String> = self.locals.keys().cloned().collect();
        self.bind(name, item, pos)?;
        self.break_stack.push(Vec::new());
        self.continue_stack.push(Vec::new());
        let result = body(self);
        let breaks = self.break_stack.pop().unwrap_or_default();
        let continues = self.continue_stack.pop().unwrap_or_default();
        self.expire(name);
        let (value, diverges) = result?;
        let mut states = continues;
        states.extend(breaks);
        if !diverges {
            states.push(self.snapshot_moved());
        }
        self.loop_boundary(pos, &outer, &base, &states)?;
        self.restore_moved(base);
        Ok(value)
    }

    fn field_type(&self, record: &str, field: &str, pos: usize) -> Result<Type, Error> {
        if !self.records.contains_key(record) {
            // Generic instantiation not expanded yet (it appears as a
            // generic call's return type); answer from the template.
            // The expansion wrapper creates the concrete decl before
            // the next pass.
            if let Some((base, args)) = split_mangled(record) {
                if let Some(template) = self.records.get(base) {
                    if template.type_params.len() == args.len() {
                        let map: HashMap<String, Type> = template
                            .type_params
                            .iter()
                            .cloned()
                            .zip(args.iter().cloned())
                            .collect();
                        if let Some((_, ty)) =
                            template.fields.iter().find(|(n, _)| n == field)
                        {
                            return Ok(subst_type(ty, &map));
                        }
                    }
                }
            }
        }
        let Some(decl) = self.records.get(record) else {
            // Channel[T]/Future[T] and other builtin record-like
            // types have methods, not fields; match the self-hosted
            // checker's clean rejection instead of panicking.
            return Err(Error::new(
                pos,
                "E217",
                format!("cannot access field '.{field}' on {record}"),
            ));
        };
        let decl = *decl;
        let (_, ty) = decl.fields.iter().find(|(n, _)| n == field).ok_or_else(|| {
            Error::new(pos, "E217", format!(
                "record '{record}' has no field '{field}' (fields: {})",
                decl.fields.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>().join(", ")
            ))
        })?;
        validate_type(ty, pos, self.records, self.enums)
    }

    // Defaults must be literal/const so they never run code or capture
    // a caller local: numbers, strings, bool, none, enum variant,
    // const reference, and arrays/maps/records/tuples of those.
    fn check_effect(&mut self, pos: usize, effect: &str, what: &str) -> Result<(), Error> {
        if self.provided.iter().any(|p| p == effect) {
            return Ok(());
        }
        if !self.used_effects.iter().any(|e| e == effect) {
            self.used_effects.push(effect.to_string());
        }
        if self.exempt {
            return Ok(());
        }
        // Non-strict: only a written needs clause binds. Strict:
        // no clause means the empty set, exactly like `pure`.
        if (self.strict || self.has_declared)
            && !self.declared.iter().any(|n| n == effect)
        {
            return Err(Error::new(
                pos,
                "E230",
                format!(
                    "'{}' uses {what} which needs '{effect}'; declare it: fn {}(...) needs {effect}",
                    self.current_fn, self.current_fn
                ),
            ));
        }
        Ok(())
    }

    /// Charge the caller for a callee: its declared needs
    /// always, and in strict mode also the effects inferred
    /// from its body, so an undeclared effect cannot hide
    /// behind an intermediate function (or a std: function,
    /// which declares nothing).
    fn charge_callee(&mut self, pos: usize, callee: &Function) -> Result<(), Error> {
        let mut effects = declared_effects(callee);
        if self.strict {
            if let Some(inferred) = self.inferred.get(&callee.name) {
                for effect in inferred {
                    if !effects.contains(effect) {
                        effects.push(effect.clone());
                    }
                }
            }
            effects.sort_by_key(|e| {
                EFFECTS.iter().position(|x| x == e).unwrap_or(EFFECTS.len())
            });
        }
        let what = if callee.name.starts_with("__lambda_") {
            "a lambda"
        } else {
            &callee.name
        };
        for effect in &effects {
            self.check_effect(pos, effect, what)?;
        }
        Ok(())
    }

    fn check_default(&mut self, e: &'a Expr, want: &Type) -> Result<(), Error> {
        fn literal(e: &Expr, consts: &HashMap<String, ConstValue>, enums: &HashMap<&str, &EnumDecl>) -> bool {
            match &e.kind {
                ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(_)
                | ExprKind::NoneLit => true,
                ExprKind::Var(name) => name == "none" || consts.contains_key(name.as_str()),
                ExprKind::Unary(op, inner) => op == "-" && literal(inner, consts, enums),
                ExprKind::Array(items) | ExprKind::Tuple(items) => items.iter().all(|i| literal(i, consts, enums)),
                ExprKind::Map(entries) => entries.iter().all(|(k, v)| literal(k, consts, enums) && literal(v, consts, enums)),
                ExprKind::Record(_, fields) => fields.iter().all(|(_, v)| literal(v, consts, enums)),
                ExprKind::Field(object, _) => matches!(&object.kind, ExprKind::Var(name) if enums.contains_key(name.as_str())),
                _ => false,
            }
        }
        if !literal(e, self.consts, self.enums) {
            return Err(Error::new(e.pos, "E203", "default value must be a literal or const (no calls or variables)"));
        }
        let got = self.value_expected(e, Some(want))?;
        self.expect(e.pos, "default value", want, got)
    }

    // Locals expire at the block boundary; inferred returns span the entire function.
    fn block(&mut self, stmts: &'a [Stmt]) -> Result<bool, Error> {
        let mut returns = false;
        let mut names = Vec::new();
        for s in stmts {
            if returns {
                return Err(Error::new(s.pos, "E210", "unreachable statement"));
            }
            borrow_conflict(s, &self.aliases)?;
            match &s.kind {
                StmtKind::Let(name, annotation, e) => {
                    let ty = match annotation {
                        Some(want) => {
                            if *want == Type::Void {
                                return Err(Error::new(
                                    s.pos,
                                    "E203",
                                    format!("variable '{name}' cannot be void"),
                                ));
                            }
                            let want = validate_type(want, s.pos, self.records, self.enums)?;
                            let got = self.value_expected(e, Some(&want))?;
                            self.expect(e.pos, "let annotation", &want, got.clone())?;
                            want
                        }
                        None => self.value(e)?,
                    };
                    let alias_source = alias_source_of(e)
                        .filter(|source| self.locals.contains_key(*source))
                        .map(str::to_string);
                    let copy = is_copy_type(&ty);
                    self.bind(name, ty.clone(), s.pos)?;
                    if !copy {
                        if let Some(source) = alias_source {
                            self.add_alias(name, &source);
                        }
                    }
                    if matches!(ty, Type::Func(..)) {
                        let binding = self.fn_binding_of(e);
                        self.closure_vars.insert(name.clone(), binding);
                    }
                    self.store_closure_container(name, e);
                    self.store_closure_append_bindings(name, e);
                    if let Some(source) = RaceWalk::path_of(e) {
                        let prefix = format!("{source}.");
                        let extra: Vec<_> = self
                            .closure_vars
                            .iter()
                            .filter(|(path, _)| {
                                path.starts_with(&prefix)
                            })
                            .map(|(path, binding)| {
                                (
                                    format!(
                                        "{name}{}",
                                        &path[source.len()..]
                                    ),
                                    binding.clone(),
                                )
                            })
                            .collect();
                        for (path, binding) in extra {
                            self.store_closure_binding(&path, binding);
                        }
                    }
                    names.push(name.as_str());
                }
                StmtKind::Assign(target, op, e) => {
                    // A plain assignment to a local does not read the
                    // old value, so it revives a moved variable. The
                    // right-hand side is checked first: `xs = xs`
                    // after a move still reads the moved value and
                    // errors. A compound assignment reads the old
                    // value, so it keeps the use-after-move error.
                    let plain_local = match (op, &target.kind) {
                        (None, ExprKind::Var(name)) if self.locals.contains_key(name.as_str()) => {
                            Some(name.clone())
                        }
                        _ => None,
                    };
                    if let Some(name) = plain_local {
                        let ty = self.locals[name.as_str()].clone();
                        self.types
                            .expr
                            .insert((self.current_fn.to_string(), target.pos), ty.clone());
                        let got = self.value_expected(e, Some(&ty))?;
                        self.expect(e.pos, "assignment", &ty, got.clone())?;
                        // The target now holds a new value: it
                        // leaves its old alias group (the other
                        // members keep the old value and its moved
                        // state) and joins the source's group when
                        // the right-hand side is a plain alias.
                        let alias_source = alias_source_of(e)
                            .filter(|source| {
                                *source != name
                                    && self.locals.contains_key(*source)
                            })
                            .map(str::to_string);
                        self.clear_alias(&name);
                        if matches!(ty, Type::Func(..)) {
                            let binding = self.fn_binding_of(e);
                            self.store_closure_binding(&name, binding);
                        }
                        self.store_closure_container(&name, e);
                        self.store_closure_append_bindings(&name, e);
                        self.moved.remove(&name);
                        self.maybe_moved.remove(&name);
                        if !is_copy_type(&ty) {
                            if let Some(source) = alias_source {
                                self.add_alias(&name, &source);
                            }
                        }
                    } else {
                        let ty = self.tarmap_get(target)?;
                        match op {
                            None => {
                                let got = self.value_expected(e, Some(&ty))?;
                                self.expect(e.pos, "assignment", &ty, got.clone())?;
                                // Storing a local (or a field/index
                                // of one) into a field/index of
                                // another local aliases the two
                                // roots: `box.items = a` puts a's
                                // value inside box, so moving
                                // either moves both.
                                if !is_copy_type(&ty) {
                                    if let (Some(root), Some(source)) =
                                        (root_var(target), alias_source_of(e))
                                    {
                                        if root != source
                                            && self.locals.contains_key(root)
                                            && self.locals.contains_key(source)
                                        {
                                            let (root, source) = (
                                                root.to_string(),
                                                source.to_string(),
                                            );
                                            self.add_alias(&root, &source);
                                        }
                                    }
                                }
                                if let Some(path) =
                                    RaceWalk::path_of(target)
                                {
                                    self.store_closure_value(&path, e);
                                }
                            }
                            Some(op) => {
                                let got = self.value(e)?;
                                let result = binary_type(op, &ty, &got, s.pos)?;
                                self.expect(s.pos, "compound assignment", &ty, result.clone())?;
                                if let ExprKind::Var(name) = &target.kind {
                                    self.clear_alias(name);
                                }
                            }
                        }
                    }
                }
                StmtKind::If(cond, yes, no) => {
                    { let got = self.value(cond)?; self.expect(cond.pos, "if condition", &Type::Bool, got)?; }
                    let before = self.snapshot_moved();
                    let then_returns = self.block(yes)?;
                    let then_state = self.snapshot_moved();
                    self.restore_moved(before.clone());
                    let else_returns = self.block(no)?;
                    let else_state = self.snapshot_moved();
                    self.merge_moved(
                        &before,
                        vec![(then_state, then_returns), (else_state, else_returns)],
                        None,
                    );
                    returns = then_returns && else_returns;
                }
                StmtKind::While(cond, body) => {
                    let outer: std::collections::HashSet<String> =
                        self.locals.keys().cloned().collect();
                    { let got = self.value(cond)?; self.expect(cond.pos, "while condition", &Type::Bool, got)?; }
                    // The condition runs before every iteration and
                    // once more on exit, so its own moves stay moved
                    // after the loop; the body must hand every outer
                    // variable back alive for the next condition.
                    let base = self.snapshot_moved();
                    self.loop_depth += 1;
                    self.break_stack.push(Vec::new());
                    self.continue_stack.push(Vec::new());
                    let result = self.block(body);
                    let breaks = self.break_stack.pop().unwrap_or_default();
                    let continues = self.continue_stack.pop().unwrap_or_default();
                    self.loop_depth -= 1;
                    let body_returns = result?;
                    let mut states = continues;
                    states.extend(breaks);
                    if !body_returns {
                        states.push(self.snapshot_moved());
                    }
                    self.loop_boundary(s.pos, &outer, &base, &states)?;
                    self.restore_moved(base);
                }
                StmtKind::For(name, source, body) => {
                    self.loop_depth += 1;
                    let result = self.iteration(s.pos, name, source, |scope| {
                        scope.block(body).map(|returns| (returns, returns))
                    });
                    self.loop_depth -= 1;
                    result?;
                }
                StmtKind::Break | StmtKind::Continue => {
                    if self.loop_depth == 0 {
                        return Err(Error::new(s.pos, "E210", "break/continue only inside a loop"));
                    }
                    let state = self.snapshot_moved();
                    let stack = if matches!(s.kind, StmtKind::Break) {
                        &mut self.break_stack
                    } else {
                        &mut self.continue_stack
                    };
                    if let Some(frame) = stack.last_mut() {
                        frame.push(state);
                    }
                }
                StmtKind::ForPair(index_name, name, source, body) => {
                    let item = self.element(source)?;
                    let base = self.snapshot_moved();
                    let outer: std::collections::HashSet<String> =
                        self.locals.keys().cloned().collect();
                    self.bind(index_name, Type::Int, s.pos)?;
                    let bound = self.bind(name, item, s.pos);
                    if let Err(err) = bound {
                        self.expire(index_name.as_str());
                        return Err(err);
                    }
                    self.loop_depth += 1;
                    self.break_stack.push(Vec::new());
                    self.continue_stack.push(Vec::new());
                    let result = self.block(body);
                    let breaks = self.break_stack.pop().unwrap_or_default();
                    let continues = self.continue_stack.pop().unwrap_or_default();
                    self.loop_depth -= 1;
                    self.expire(index_name.as_str());
                    self.expire(name.as_str());
                    let body_returns = result?;
                    let mut states = continues;
                    states.extend(breaks);
                    if !body_returns {
                        states.push(self.snapshot_moved());
                    }
                    self.loop_boundary(s.pos, &outer, &base, &states)?;
                    self.restore_moved(base);
                }
                StmtKind::Match(subject, cases, otherwise) => {
                    let subject_ty = self.value(subject)?;
                    if matches!(subject_ty, Type::Void | Type::Func(..)) {
                        return Err(Error::new(subject.pos, "E211", format!("cannot match on {subject_ty}")));
                    }
                    // Exhaustiveness is judged now but reported
                    // after every case body is checked, so an
                    // error inside a case keeps its own message.
                    let missing =
                        self.match_missing(&subject_ty, cases, otherwise);
                    let before = self.snapshot_moved();
                    let mut all_return = missing.is_none();
                    let mut branches = Vec::new();
                    for (pattern, body) in cases {
                        self.restore_moved(before.clone());
                        let case_returns = if let Some((kind, name, name_pos)) =
                            match_binding(pattern)
                        {
                            let inner = match (kind, &subject_ty) {
                                ("some", Type::Optional(inner)) => (**inner).clone(),
                                ("ok", Type::Result(ok, _)) => (**ok).clone(),
                                ("err", Type::Result(_, err)) => (**err).clone(),
                                _ => {
                                    return Err(Error::new(
                                        pattern.pos,
                                        "E211",
                                        format!(
                                            "match case {kind}(...) needs {}, got {subject_ty}",
                                            if kind == "some" {
                                                "an optional T?"
                                            } else {
                                                "a result T!"
                                            }
                                        ),
                                    ));
                                }
                            };
                            self.types.expr.insert(
                                (self.current_fn.to_string(), pattern.pos),
                                subject_ty.clone(),
                            );
                            self.types
                                .expr
                                .insert((self.current_fn.to_string(), name_pos), inner.clone());
                            self.bind(name, inner, name_pos)?;
                            let result = self.block(body);
                            self.expire(name);
                            result?
                        } else {
                            let got = self.value_expected(pattern, Some(&subject_ty))?;
                            self.expect(pattern.pos, "match case", &subject_ty, got.clone())?;
                            self.block(body)?
                        };
                        all_return &= case_returns;
                        branches.push((self.snapshot_moved(), case_returns));
                    }
                    // Without a default arm, matching nothing is one
                    // more fall-through path with the entry state,
                    // unless the cases already cover every value.
                    let implicit = if otherwise.is_empty() {
                        if missing.is_none() {
                            None
                        } else {
                            Some(before.clone())
                        }
                    } else {
                        self.restore_moved(before.clone());
                        let else_returns = self.block(otherwise)?;
                        all_return &= else_returns;
                        branches.push((self.snapshot_moved(), else_returns));
                        None
                    };
                    self.merge_moved(&before, branches, implicit);
                    if let Some(message) = missing {
                        return Err(Error::new(s.pos, "E211", message));
                    }
                    returns = all_return;
                }
                StmtKind::LetPattern(pattern_names, record_pattern, e) => {
                    let source_ty = self.value(e)?;
                    let item_types: Vec<Type> = if *record_pattern {
                        let Type::Record(record) = &source_ty else {
                            return Err(Error::new(e.pos, "E211", format!("record destructuring needs a record, got {source_ty}")));
                        };
                        let record = record.clone();
                        pattern_names.iter().map(|f| self.field_type(&record, f, s.pos)).collect::<Result<_, _>>()?
                    } else {
                        match &source_ty {
                            Type::Tuple(items) => {
                                if items.len() != pattern_names.len() {
                                    return Err(Error::new(s.pos, "E211", format!("tuple has {} values, pattern has {}", items.len(), pattern_names.len())));
                                }
                                items.clone()
                            }
                            Type::Array(item) => vec![(**item).clone(); pattern_names.len()],
                            ty => return Err(Error::new(e.pos, "E211", format!("cannot destructure {ty}; use [a, b], (a, b) or {{field}}"))),
                        }
                    };
                    for (name, ty) in pattern_names.iter().zip(item_types) {
                        self.bind(name, ty, s.pos)?;
                        names.push(name.as_str());
                    }
                }
                StmtKind::IfLet(name, source, yes, no, is_ok) => {
                    let source_ty = self.value(source)?;
                    let inner = match (&source_ty, is_ok) {
                        (Type::Optional(inner), false) => (**inner).clone(),
                        (Type::Result(ok, _), true) => (**ok).clone(),
                        _ => return Err(Error::new(source.pos, "E211", format!(
                            "{} needs {}, got {source_ty}",
                            if *is_ok { "if ok" } else { "if let" },
                            if *is_ok { "a result T!" } else { "an optional T?" }
                        ))),
                    };
                    let before = self.snapshot_moved();
                    self.bind(name, inner, s.pos)?;
                    let then_result = self.block(yes);
                    self.expire(name.as_str());
                    let then_returns = then_result?;
                    let then_state = self.snapshot_moved();
                    self.restore_moved(before.clone());
                    let else_returns = self.block(no)?;
                    let else_state = self.snapshot_moved();
                    self.merge_moved(
                        &before,
                        vec![(then_state, then_returns), (else_state, else_returns)],
                        None,
                    );
                    returns = then_returns && else_returns && !no.is_empty();
                }
                StmtKind::Return(e) => {
                    let (pos, ty) = match e {
                        Some(e) => {
                            let known = self.ret.clone();
                            (e.pos, self.expr_expected(e, known.as_ref())?)
                        }
                        None => (s.pos, Type::Void),
                    };
                    if let Some(want) = self.ret.clone() {
                        self.expect(pos, "return", &want, ty.clone())?;
                    } else {
                        self.ret = Some(ty);
                    }
                    returns = true;
                }
                StmtKind::Expr(e) => {
                    self.expr(e)?;
                }
                StmtKind::Provide(effects, body) => {
                    if self.strict {
                        for effect in effects {
                            let normalized = normalize_effect(effect);
                            if normalized != "pure"
                                && !EFFECTS.contains(&normalized)
                            {
                                return Err(Error::new(
                                    s.pos,
                                    "E233",
                                    format!(
                                        "provide names unknown effect '{effect}'; known effects: fs, net, clock, env, process, random, io, pure"
                                    ),
                                ));
                            }
                        }
                    }
                    let mark = self.provided.len();
                    self.provided.extend(
                        effects
                            .iter()
                            .map(|e| normalize_effect(e).to_string()),
                    );
                    let result = self.block(body);
                    self.provided.truncate(mark);
                    returns = result?;
                }
                StmtKind::Throw(e) => {
                    let ty = self.value(e)?;
                    if ty == Type::Void {
                        return Err(Error::new(e.pos, "E212", "cannot throw void"));
                    }
                    let state = self.snapshot_moved();
                    if let Some(frame) = self.throw_stack.last_mut() {
                        frame.push(state);
                    }
                    returns = true;
                }
                StmtKind::TryCatch(body, name, ty, catch_body, finally_body) => {
                    let before = self.snapshot_moved();
                    self.throw_stack.push(Vec::new());
                    let body_result = self.block(body);
                    let throws = self.throw_stack.pop().unwrap_or_default();
                    let body_returns = body_result?;
                    let body_state = self.snapshot_moved();
                    let catch_ty = match ty {
                        Some(ty) => {
                            validate_type(ty, s.pos, self.records, self.enums)?
                        }
                        None => Type::Str,
                    };
                    // The catch arm starts where a throw left the
                    // body: definitely moved only when every explicit
                    // throw moved it. With no explicit throw, an
                    // exception may arrive before any move, so the
                    // entry state is the state before the body.
                    if throws.is_empty() {
                        self.restore_moved(before.clone());
                    } else {
                        let branches: Vec<(MovedState, bool)> =
                            throws.into_iter().map(|state| (state, false)).collect();
                        self.merge_moved(&before, branches, None);
                    }
                    self.bind(name, catch_ty, s.pos)?;
                    let catch_result = self.block(catch_body);
                    self.expire(name.as_str());
                    let catch_returns = catch_result?;
                    let catch_state = self.snapshot_moved();
                    self.merge_moved(
                        &before,
                        vec![(body_state, body_returns), (catch_state, catch_returns)],
                        None,
                    );
                    let finally_returns = self.block(finally_body)?;
                    returns = (body_returns && catch_returns) || finally_returns;
                }
            }
        }
        for name in names {
            self.expire(name);
        }
        Ok(returns)
    }

    fn value(&mut self, e: &'a Expr) -> Result<Type, Error> {
        self.value_expected(e, None)
    }

    // An expected type gives empty map/array literals (and ternary
    // branches holding them) the type they cannot infer alone.
    fn value_expected(&mut self, e: &'a Expr, expected: Option<&Type>) -> Result<Type, Error> {
        let ty = self.expr_expected(e, expected)?;
        if ty == Type::Void && expected != Some(&Type::Void) {
            return Err(Error::new(e.pos, "E212", "cannot use void as a value"));
        }
        Ok(ty)
    }

    fn expr_expected(&mut self, e: &'a Expr, expected: Option<&Type>) -> Result<Type, Error> {
        // Optional/result coercion: `let x: int? = 3`, `return none`,
        // `return ok(1)` / `return err("no")` in a T! function.
        if let Some(want) = expected {
            match (want, &e.kind) {
                (Type::Optional(_), ExprKind::NoneLit) => {
                    self.types.expr.insert((self.current_fn.to_string(), e.pos), want.clone());
                    return Ok(want.clone());
                }
                (Type::Optional(_), ExprKind::Var(name)) if name == "none"
                    && !self.locals.contains_key(name.as_str()) => {
                    self.types.expr.insert((self.current_fn.to_string(), e.pos), want.clone());
                    return Ok(want.clone());
                }
                (Type::Optional(inner), ExprKind::Call(name, args))
                    if name == "some" && args.len() == 1
                        && !self.locals.contains_key(name.as_str())
                        && !self.ids.contains_key(name.as_str()) =>
                {
                    let got = self.value_expected(&args[0], Some(inner))?;
                    self.expect(args[0].pos, "some value", inner, got)?;
                    self.types
                        .expr
                        .insert((self.current_fn.to_string(), e.pos), want.clone());
                    return Ok(want.clone());
                }
                (Type::Optional(inner), kind)
                    if !matches!(kind, ExprKind::Choose(..)) =>
                {
                    let got = self.expr_expected(e, Some(inner))?;
                    if self.compatible(inner, &got) {
                        if got != **inner {
                            self.types.coerce.insert(
                                (self.current_fn.to_string(), e.pos),
                                (got.clone(), (**inner).clone()),
                            );
                        }
                        self.types.coerced.insert((self.current_fn.to_string(), e.pos));
                        self.types.expr.insert((self.current_fn.to_string(), e.pos), want.clone());
                        return Ok(want.clone());
                    }
                    if got == *want {
                        return Ok(got);
                    }
                    return Err(Error::new(e.pos, "E211", format!("expected {want}, got {got}")));
                }
                (Type::Result(ok, _), ExprKind::Call(name, args))
                    if name == "ok" && args.len() == 1
                        && !self.locals.contains_key(name.as_str())
                        && !self.ids.contains_key(name.as_str()) =>
                {
                    let got = self.value_expected(&args[0], Some(ok))?;
                    self.expect(args[0].pos, "ok value", ok, got.clone())?;
                    self.types.expr.insert((self.current_fn.to_string(), e.pos), want.clone());
                    return Ok(want.clone());
                }
                (Type::Result(_, err), ExprKind::Call(name, args))
                    if name == "err" && args.len() == 1
                        && !self.locals.contains_key(name.as_str())
                        && !self.ids.contains_key(name.as_str()) =>
                {
                    let got = self.value_expected(&args[0], Some(err))?;
                    self.expect(args[0].pos, "err value", err, got.clone())?;
                    self.types.expr.insert((self.current_fn.to_string(), e.pos), want.clone());
                    return Ok(want.clone());
                }
                _ => {}
            }
        }
        let ty = match (&e.kind, expected) {
            (ExprKind::Map(entries), Some(Type::Map(value_ty))) => {
                for (key, value) in entries {
                    { let got = self.value(key)?; self.expect(key.pos, "map key", &Type::Str, got)?; }
                    let got = self.value_expected(value, Some(value_ty))?;
                    self.expect(value.pos, "map value", value_ty, got.clone())?;
                }
                Type::Map(value_ty.clone())
            }
            (ExprKind::Array(items), Some(Type::Array(item_ty))) => {
                for item in items {
                    if let ExprKind::Spread(inner) = &item.kind {
                        let want = Type::Array(item_ty.clone());
                        let got = self.value_expected(inner, Some(&want))?;
                        self.expect(inner.pos, "spread element", &want, got.clone())?;
                        self.types.expr.insert((self.current_fn.to_string(), item.pos), want);
                    } else {
                        let got = self.value_expected(item, Some(item_ty))?;
                        self.expect(item.pos, "array element", item_ty, got.clone())?;
                    }
                }
                Type::Array(item_ty.clone())
            }
            (ExprKind::Choose(cond, yes, no), Some(want)) if *want != Type::Void => {
                { let got = self.value(cond)?; self.expect(cond.pos, "ternary condition", &Type::Bool, got)?; }
                let before = self.snapshot_moved();
                let got = self.value_expected(yes, Some(want))?;
                self.expect(yes.pos, "ternary branches", want, got.clone())?;
                let yes_state = self.snapshot_moved();
                self.restore_moved(before.clone());
                let got = self.value_expected(no, Some(want))?;
                self.expect(no.pos, "ternary branches", want, got.clone())?;
                let no_state = self.snapshot_moved();
                self.merge_moved(&before, vec![(yes_state, false), (no_state, false)], None);
                want.clone()
            }
            _ => return self.expr(e),
        };
        self.types.expr.insert((self.current_fn.to_string(), e.pos), ty.clone());
        Ok(ty)
    }

    // The type of an assignment target, rejecting targets that cannot
    // be mutated: array/bytes elements are immutable values.
    fn tarmap_get(&mut self, e: &'a Expr) -> Result<Type, Error> {
        match &e.kind {
            ExprKind::Var(name) if self.consts.contains_key(name.as_str()) => Err(Error::new(
                e.pos,
                "E219",
                format!("cannot assign to const '{name}'"),
            )),
            ExprKind::Var(_) | ExprKind::Field(_, _) => self.value(e),
            ExprKind::Index(container, _) => {
                let container_ty = self.types.expr.get(&(self.current_fn.to_string(), container.pos)).cloned();
                let ty = self.value(e)?;
                // value() just recorded the container type.
                let container_ty = container_ty
                    .or_else(|| self.types.expr.get(&(self.current_fn.to_string(), container.pos)).cloned())
                    .unwrap();
                if matches!(container_ty, Type::Map(_)) {
                    Ok(ty)
                } else {
                    Err(Error::new(
                        e.pos,
                        "E218",
                        format!(
                            "cannot assign into {container_ty}; arrays and bytes are immutable, use append and assign the result back"
                        ),
                    ))
                }
            }
            _ => Err(Error::new(
                e.pos,
                "E218",
                "assignment target must be a variable, record field, or map entry",
            )),
        }
    }

    fn element(&mut self, e: &'a Expr) -> Result<Type, Error> {
        match self.value(e)? {
            Type::Array(item) => Ok(*item),
            // Iterating a map yields its keys in insertion order.
            Type::Map(_) => Ok(Type::Str),
            ty => Err(Error::new(
                e.pos,
                "E215",
                format!("expected an array or map, got {ty}"),
            )),
        }
    }

    fn expr(&mut self, e: &'a Expr) -> Result<Type, Error> {
        if let Some(ty) = self.chain_types.get(&e.pos) {
            return Ok(ty.clone());
        }
        if self.chain_level {
            self.chain_level = false;
            return self.expr_inner(e);
        }
        // A long `a ?? b ?? c ...` chain is right-deep; fold it
        // operand by operand instead of recursing per operand.
        if matches!(&e.kind, ExprKind::Binary(op, ..) if op == "??") {
            let mut levels: Vec<&'a Expr> = Vec::new();
            let mut operands: Vec<&'a Expr> = Vec::new();
            let mut cur = e;
            while let ExprKind::Binary(op, left, right) = &cur.kind {
                if op != "??" {
                    break;
                }
                levels.push(cur);
                operands.push(left);
                cur = right;
            }
            if levels.len() >= CHAIN_FOLD_MIN {
                operands.push(cur);
                return self.expr_coalesce_chain(&levels, &operands);
            }
        }
        let (levels, bottom) = chain_spine(e);
        if levels.len() < CHAIN_FOLD_MIN {
            return self.expr_inner(e);
        }
        // Fold a long flat chain bottom-up: check the bottom
        // operand, record its type, then run the ordinary arm
        // for one level at a time. Each arm's check of its left
        // operand hits the recorded type instead of recursing
        // down the whole chain; right operands, index
        // expressions, and later arguments are nested contexts
        // and fold their own chains. Diagnostics, ownership
        // snapshots, and recorded expression types are the
        // recursive path's, level by level.
        let result = (|| {
            let enum_bottom = match (&levels[0].kind, &bottom.kind) {
                (ExprKind::Field(..), ExprKind::Var(name))
                    if self.enums.contains_key(name.as_str()) =>
                {
                    Some(Type::Enum(name.clone()))
                }
                _ => None,
            };
            if let Some(ty) = enum_bottom {
                // `Status.Done...`: the enum name is not a value;
                // the field arm records it and judges the variant.
                self.types
                    .expr
                    .insert((self.current_fn.to_string(), bottom.pos), ty.clone());
                self.chain_types.insert(bottom.pos, ty);
            } else if !empty_literal(bottom) && !is_none_expr(bottom) {
                // An empty literal or `none` at the bottom takes
                // its type from the first level's expectation
                // (a pipe into a typed parameter), so it is
                // checked by that level, not here.
                let ty = self.value(bottom)?;
                self.chain_types.insert(bottom.pos, ty);
            }
            let mut ty = Type::Void;
            for (index, level) in levels.iter().enumerate() {
                self.chain_level = true;
                let checked = self.expr(level);
                self.chain_level = false;
                ty = checked?;
                if index + 1 < levels.len() && ty == Type::Void {
                    return Err(Error::new(
                        level.pos,
                        "E212",
                        "cannot use void as a value",
                    ));
                }
                self.chain_types.insert(level.pos, ty.clone());
            }
            Ok(ty)
        })();
        self.chain_types.remove(&bottom.pos);
        for level in &levels {
            self.chain_types.remove(&level.pos);
        }
        result
    }

    // `o0 ?? o1 ?? ... ?? on` with at least CHAIN_FOLD_MIN
    // operators, checked operand by operand with the recursive
    // arm's types, diagnostics, and ownership merges: each
    // fallback runs only when every operand before it is none,
    // so its moves merge with the skip path, innermost first.
    fn expr_coalesce_chain(
        &mut self,
        levels: &[&'a Expr],
        operands: &[&'a Expr],
    ) -> Result<Type, Error> {
        let mut inners: Vec<Type> = Vec::new();
        let mut befores: Vec<MovedState> = Vec::new();
        for operand in &operands[..operands.len() - 1] {
            let a = self.value(operand)?;
            let Type::Optional(inner) = &a else {
                return Err(Error::new(
                    operand.pos,
                    "E213",
                    format!("?? needs an optional on the left, got {a}"),
                ));
            };
            inners.push((**inner).clone());
            befores.push(self.snapshot_moved());
        }
        let last = operands[operands.len() - 1];
        let last_inner = inners[inners.len() - 1].clone();
        let mut got = if is_none_expr(last) {
            let a = Type::Optional(Box::new(last_inner.clone()));
            self.types
                .expr
                .insert((self.current_fn.to_string(), last.pos), a.clone());
            a
        } else {
            self.value_expected(last, Some(&last_inner))?
        };
        // Unwind: each level's fallback type is the result of
        // the level inside it, judged against that level's
        // optional inner type, and its ownership state merges
        // with the skip path taken before the fallback.
        for index in (0..levels.len()).rev() {
            let inner = &inners[index];
            let a = Type::Optional(Box::new(inner.clone()));
            let ty = if got == *inner {
                inner.clone()
            } else if got == a {
                a
            } else {
                let right_pos = match &levels[index].kind {
                    ExprKind::Binary(_, _, right) => right.pos,
                    _ => levels[index].pos,
                };
                return Err(Error::new(
                    right_pos,
                    "E211",
                    format!(
                        "?? fallback: expected {inner} or {}, got {got}",
                        Type::Optional(Box::new(inner.clone()))
                    ),
                ));
            };
            self.types
                .expr
                .insert((self.current_fn.to_string(), levels[index].pos), ty.clone());
            let state = self.snapshot_moved();
            let before = befores[index].clone();
            self.merge_moved(&before, vec![(state, false)], Some(before.clone()));
            got = ty;
        }
        Ok(got)
    }

    fn expr_inner(&mut self, e: &'a Expr) -> Result<Type, Error> {
        use Type::*;
        let ty = match &e.kind {
            ExprKind::Int(_) => Int,
            ExprKind::Float(_) => Float,
            ExprKind::Bool(_) => Bool,
            ExprKind::Str(_) => Str,
            ExprKind::Var(name) => {
                if self.moved.contains(name) {
                    return Err(Error::new(
                        e.pos,
                        "E231",
                        format!("'{name}' was moved and cannot be used again; assign a new value to '{name}' first"),
                    ));
                }
                if name == "none" && !self.locals.contains_key(name.as_str())
                    && !self.consts.contains_key(name.as_str()) && !self.ids.contains_key(name.as_str())
                {
                    return Err(Error::new(e.pos, "E211", "none needs an optional type, as in let x: int? = none"));
                }
                if self.locals.contains_key(name.as_str()) || self.consts.contains_key(name.as_str()) {
                    self.local(name, e.pos)?
                } else if self.ids.contains_key(name.as_str()) {
                    if !self.program[self.ids[name.as_str()]].type_params.is_empty() {
                        return Err(Error::new(
                            e.pos,
                            "E216",
                            format!(
                                "generic function '{name}' must be called so its type parameters can be inferred"
                            ),
                        ));
                    }
                    // Function value: fn(params) -> ret. A lambda
                    // captures enclosing locals by reference: resolve
                    // its free variables against the current scope,
                    // box those locals, then check the lambda body
                    // now so its return type is known here.
                    if name.starts_with("__lambda_")
                        && !self.types.checked_fns.contains(name.as_str())
                    {
                        let lambda = &self.program[self.ids[name.as_str()]];
                        let mut captures = Vec::new();
                        for free in free_vars(lambda, self.program, self.ids) {
                            if let Some(ty) = self.locals.get(&free).cloned() {
                                captures.push((free.clone(), ty));
                                let boxed = self
                                    .types
                                    .boxed
                                    .entry(self.current_fn.to_string())
                                    .or_default();
                                if !boxed.contains(&free) {
                                    boxed.push(free);
                                }
                            }
                        }
                        self.types.captures.insert(name.clone(), captures);
                        self.types
                            .closure_env
                            .insert(name.clone(), self.closure_vars.clone());
                        let ctx = CheckCtx {
                            program: self.program,
                            ids: self.ids,
                            records: self.records,
                            enums: self.enums,
                            signatures: self.signatures,
                            consts: self.consts,
                            externs: self.externs,
                            options: self.options,
                            inferred: self.inferred,
                            summaries: self.summaries,
                        };
                        let index = self.ids[name.as_str()];
                        check_one(&ctx, self.types, index)?;
                    }
                    if self.strict {
                        // Taking a function (or lambda) as a
                        // value charges its effects here: the
                        // eventual call through the value cannot
                        // be traced, and a lambda has no needs
                        // clause of its own.
                        let callee = &self.program[self.ids[name.as_str()]];
                        self.charge_callee(e.pos, callee)?;
                    }
                    let params = self.signatures[name.as_str()].clone();
                    let ret = self.types.ret.get(name.as_str()).cloned().ok_or_else(|| {
                        Error::new(e.pos, "E205", format!("function '{name}' used as a value needs a return type annotation"))
                    })?;
                    Func(params, Box::new(ret))
                } else {
                    self.local(name, e.pos)?
                }
            }
            ExprKind::NoneLit => {
                return Err(Error::new(e.pos, "E211", "none needs an optional type, as in let x: int? = none"));
            }
            ExprKind::Tuple(items) => {
                let mut tys = Vec::new();
                for item in items { tys.push(self.value(item)?); }
                Tuple(tys)
            }
            ExprKind::Template(parts) => {
                for part in parts {
                    let ty = self.value(part)?;
                    if ty == Void {
                        return Err(Error::new(part.pos, "E212", "cannot interpolate void"));
                    }
                }
                Str
            }
            ExprKind::Spread(_) => {
                return Err(Error::new(e.pos, "E211", "spread ... only inside an array literal or a call"));
            }
            ExprKind::Try(inner) => {
                let inner_ty = self.value(inner)?;
                let Result(ok, err) = &inner_ty else {
                    return Err(Error::new(inner.pos, "E211", format!("try needs a result T!, got {inner_ty}")));
                };
                match &self.ret {
                    Some(Result(_, want_err)) if want_err == err => (**ok).clone(),
                    Some(other) => return Err(Error::new(e.pos, "E211", format!(
                        "try propagates {err} errors; this function must return a result with that error type, got {other}"
                    ))),
                    None => return Err(Error::new(e.pos, "E211", "try needs the function to declare a result return type, as in -> int!")),
                }
            }
            ExprKind::Move(inner) => {
                let ty = self.value(inner)?;
                if let ExprKind::Var(name) = &inner.kind {
                    if !is_copy_type(&ty) {
                        // Moving through one alias moves the
                        // whole group: `let b = a; move a` leaves
                        // `b` moved too, and vice versa.
                        for member in alias_group(&self.aliases, name) {
                            self.moved.insert(member.clone());
                            self.maybe_moved.insert(member);
                        }
                    }
                } else {
                    return Err(Error::new(
                        inner.pos,
                        "E231",
                        "move needs a variable, as in move xs",
                    ));
                }
                ty
            }
            ExprKind::Borrow(inner) => {
                // A borrow is a plain read: it checks the variable
                // is still alive and leaves ownership untouched, so
                // the variable stays usable in later statements.
                // Conflicts with a move/assign of the same variable
                // in this statement were rejected by borrow_conflict.
                let ExprKind::Var(name) = &inner.kind else {
                    return Err(Error::new(
                        inner.pos,
                        "E232",
                        "borrow needs a variable, as in borrow xs",
                    ));
                };
                if !self.locals.contains_key(name.as_str())
                    && (self.consts.contains_key(name.as_str())
                        || self.ids.contains_key(name.as_str()))
                {
                    return Err(Error::new(
                        inner.pos,
                        "E232",
                        format!("borrow needs a local variable, as in borrow {name}"),
                    ));
                }
                self.value(inner)?
            }
            ExprKind::Await(inner) => {
                let inner_ty = self.value(inner)?;
                match &inner_ty {
                    Record(name) => match split_mangled(name) {
                        Some(("Future", args)) if args.len() == 1 => args[0].clone(),
                        _ => {
                            return Err(Error::new(
                                inner.pos,
                                "E211",
                                format!("await needs a Future[T], got {inner_ty}"),
                            ))
                        }
                    },
                    _ => {
                        return Err(Error::new(
                            inner.pos,
                            "E211",
                            format!("await needs a Future[T], got {inner_ty}"),
                        ))
                    }
                }
            }
            ExprKind::Comprehension(projection, name, source, predicate) => {
                let projected = self.iteration(e.pos, name, source, |scope| {
                    if let Some(test) = predicate {
                        { let got = scope.value(test)?; scope.expect(test.pos, "comprehension filter", &Bool, got)?; }
                    }
                    scope.value(projection).map(|ty| (ty, false))
                })?;
                if matches!(projected, Tuple(_)) {
                    return Err(Error::new(projection.pos, "E203", "comprehension cannot produce tuples; use a record"));
                }
                Array(Box::new(projected))
            }
            ExprKind::Array(items) => {
                if items.is_empty() {
                    return Err(Error::new(
                        e.pos,
                        "E214",
                        "cannot infer the type of an empty array; annotate it, as in let xs: [int] = []",
                    ));
                }
                // Infer from the first element that is not an empty
                // literal, so [[], [1]] and [{}, {"a": 1}] type-check.
                let seed = items.iter().find(|item| !empty_literal(item));
                let item = match seed {
                    Some(seed) => match &seed.kind {
                        ExprKind::Spread(inner) => match self.value(inner)? {
                            Array(item) => *item,
                            ty => return Err(Error::new(inner.pos, "E211", format!("spread needs an array, got {ty}"))),
                        },
                        _ => self.value(seed)?,
                    },
                    None => {
                        return Err(Error::new(
                            e.pos,
                            "E214",
                            "cannot infer the type of an empty array; annotate it, as in let xs: [int] = []",
                        ))
                    }
                };
                for element in items {
                    if std::ptr::eq(element, seed.unwrap()) {
                        if matches!(element.kind, ExprKind::Spread(_)) {
                            self.types.expr.insert((self.current_fn.to_string(), element.pos), Array(Box::new(item.clone())));
                        }
                        continue;
                    }
                    if let ExprKind::Spread(inner) = &element.kind {
                        let want = Array(Box::new(item.clone()));
                        let got = self.value_expected(inner, Some(&want))?;
                        self.expect(inner.pos, "spread element", &want, got.clone())?;
                        self.types.expr.insert((self.current_fn.to_string(), element.pos), want);
                    } else {
                        let got = self.value_expected(element, Some(&item))?;
                        self.expect(element.pos, "array element", &item, got.clone())?;
                    }
                }
                Array(Box::new(item))
            }
            ExprKind::Map(entries) => {
                if entries.is_empty() {
                    return Err(Error::new(
                        e.pos,
                        "E218",
                        "cannot infer the type of an empty map; annotate it, as in let m: {str:int} = {}",
                    ));
                }
                let seed = entries.iter().find(|(_, value)| !empty_literal(value));
                let value_ty = match seed {
                    Some((_, value)) => self.value(value)?,
                    None => {
                        return Err(Error::new(
                            e.pos,
                            "E218",
                            "cannot infer the map value type; annotate it, as in let m: {str:{str:int}} = {}",
                        ))
                    }
                };
                for (key, value) in entries {
                    { let got = self.value(key)?; self.expect(key.pos, "map key", &Str, got)?; }
                    if seed.is_some_and(|(_, seed_value)| std::ptr::eq(value, seed_value)) {
                        continue;
                    }
                    let got = self.value_expected(value, Some(&value_ty))?;
                    self.expect(value.pos, "map value", &value_ty, got.clone())?;
                }
                Map(Box::new(value_ty))
            }
            ExprKind::Record(name, fields) => {
                let decl = self.records.get(name.as_str()).ok_or_else(|| {
                    Error::new(
                        e.pos,
                        "E216",
                        format!("unknown record '{name}'; declare it with `record {name} {{ ... }}`"),
                    )
                })?;
                let decl = *decl;
                if !decl.type_params.is_empty() {
                    return Err(Error::new(
                        e.pos,
                        "E216",
                        format!(
                            "record '{name}' is generic; write {name}[{}]{{...}}",
                            decl.type_params.join(", ")
                        ),
                    ));
                }
                for (field, value) in fields {
                    let want = self.field_type(name, field, value.pos)?;
                    if fields.iter().filter(|(f, _)| f == field).count() > 1 {
                        return Err(Error::new(value.pos, "E217", format!("record '{name}' field '{field}' given twice")));
                    }
                    let got = self.value_expected(value, Some(&want))?;
                    self.expect(value.pos, &format!("field '{field}'"), &want, got.clone())?;
                }
                // Fields with defaults may be omitted; check the default here.
                for (index, (field, _)) in decl.fields.iter().enumerate() {
                    if !fields.iter().any(|(given, _)| given == field) {
                        if let Some(default) = decl.defaults.get(index).and_then(|d| d.as_ref()) {
                            let want = self.field_type(name, field, e.pos)?;
                            self.check_default(default, &want)?;
                        }
                    }
                }
                let missing: Vec<&str> = decl
                    .fields
                    .iter()
                    .enumerate()
                    .filter(|(index, (f, _))| {
                        !fields.iter().any(|(given, _)| given == f)
                            && decl.defaults.get(*index).is_none_or(|d| d.is_none())
                    })
                    .map(|(_, (f, _))| f.as_str())
                    .collect();
                if !missing.is_empty() {
                    return Err(Error::new(
                        e.pos,
                        "E217",
                        format!("record '{name}' is missing field(s): {}", missing.join(", ")),
                    ));
                }
                Record(name.clone())
            }
            ExprKind::Field(object, field) => {
                // Enum variant: Status.Done
                if let ExprKind::Var(name) = &object.kind {
                    if let Some(decl) = self.enums.get(name.as_str()) {
                        if decl.variants.iter().any(|v| v == field) {
                            self.types.expr.insert((self.current_fn.to_string(), object.pos), Enum(name.clone()));
                            Enum(name.clone())
                        } else {
                            return Err(Error::new(e.pos, "E217", format!(
                                "enum '{name}' has no variant '{field}' (variants: {})",
                                decl.variants.join(", ")
                            )));
                        }
                    } else {
                        let object_ty = self.value(object)?;
                        match &object_ty {
                            Record(record) => self.field_type(&record.clone(), field, e.pos)?,
                            ty => return Err(Error::new(e.pos, "E217", format!("cannot access field '.{field}' on {ty}"))),
                        }
                    }
                } else {
                    let object_ty = self.value(object)?;
                    match &object_ty {
                        Record(record) => self.field_type(&record.clone(), field, e.pos)?,
                        ty => return Err(Error::new(e.pos, "E217", format!("cannot access field '.{field}' on {ty}"))),
                    }
                }
            }
            ExprKind::OptField(object, field) => {
                let object_ty = self.value(object)?;
                match &object_ty {
                    Optional(inner) => match &**inner {
                        Record(record) => Optional(Box::new(
                            self.field_type(&record.clone(), field, e.pos)
                                .map_err(|mut err| {
                                    if err.msg.starts_with("cannot access field") {
                                        err.msg.push('?');
                                    }
                                    err
                                })?,
                        )),
                        ty => return Err(Error::new(e.pos, "E217", format!("cannot access field '.{field}' on {ty}?"))),
                    },
                    ty => return Err(Error::new(e.pos, "E217", format!("?. needs an optional record, got {ty}"))),
                }
            }
            ExprKind::Slice(container, start, end) => {
                let container_ty = self.value(container)?;
                if !matches!(container_ty, Bytes | Array(_) | Str) {
                    return Err(Error::new(container.pos, "E215", format!("cannot slice {container_ty}; expected an array, str or bytes")));
                }
                if let Some(start) = start {
                    { let got = self.value(start)?; self.expect(start.pos, "slice start", &Int, got)?; }
                }
                if let Some(end) = end {
                    { let got = self.value(end)?; self.expect(end.pos, "slice end", &Int, got)?; }
                }
                container_ty
            }
            ExprKind::Index(container, index) => {
                let container_ty = self.value(container)?;
                match container_ty {
                    Bytes => {
                        { let got = self.value(index)?; self.expect(index.pos, "bytes index", &Int, got)?; }
                        Int
                    }
                    Array(item) => {
                        { let got = self.value(index)?; self.expect(index.pos, "array index", &Int, got)?; }
                        *item
                    }
                    Map(value_ty) => {
                        { let got = self.value(index)?; self.expect(index.pos, "map key", &Str, got)?; }
                        *value_ty
                    }
                    Tuple(items) => {
                        let ExprKind::Int(n) = index.kind else {
                            return Err(Error::new(index.pos, "E215", "tuple index must be a literal, as in pair[0]"));
                        };
                        self.types.expr.insert((self.current_fn.to_string(), index.pos), Int);
                        items.get(n as usize).cloned().ok_or_else(|| {
                            Error::new(index.pos, "E215", format!("tuple has {} values, index {n} is out of range", items.len()))
                        })?
                    }
                    Str => {
                        { let got = self.value(index)?; self.expect(index.pos, "str index", &Int, got)?; }
                        Str
                    }
                    ty => {
                        return Err(Error::new(
                            container.pos,
                            "E215",
                            format!("cannot index {ty}; expected an array, map or bytes"),
                        ))
                    }
                }
            }
            ExprKind::Unary(op, operand) => {
                let ty = self.value(operand)?;
                match (op.as_str(), &ty) {
                    ("-" | "~", Int) | ("-", Float) | ("!", Bool) => ty,
                    _ => {
                        return Err(Error::new(
                            e.pos,
                            "E213",
                            format!("cannot apply '{op}' to {ty}"),
                        ))
                    }
                }
            }
            ExprKind::Binary(op, left, right) if op == "??" => {
                let a = self.value(left)?;
                let Optional(inner) = &a else {
                    return Err(Error::new(left.pos, "E213", format!("?? needs an optional on the left, got {a}")));
                };
                let inner = (**inner).clone();
                if is_none_expr(right) {
                    self.types.expr.insert((self.current_fn.to_string(), right.pos), a.clone());
                    a
                } else {
                    // The fallback only runs when the left is none,
                    // so its moves merge with the skip path.
                    let before = self.snapshot_moved();
                    let got = self.value_expected(right, Some(&inner))?;
                    let right_state = self.snapshot_moved();
                    self.merge_moved(&before, vec![(right_state, false)], Some(before.clone()));
                    if got == inner {
                        inner
                    } else if got == a {
                        a
                    } else {
                        return Err(Error::new(right.pos, "E211", format!("?? fallback: expected {inner} or {a}, got {got}")));
                    }
                }
            }
            ExprKind::Binary(op, left, right) if op == "in" => {
                let a = self.value(left)?;
                let b = self.value(right)?;
                match (&a, &b) {
                    (Str, Str) => Bool,
                    (_, Array(item)) if **item == a => Bool,
                    (_, Map(_)) if a == Str => Bool,
                    _ => return Err(Error::new(e.pos, "E213", format!("cannot use 'in' with {a} and {b}; use x in [..], key in map, or sub in text"))),
                }
            }
            ExprKind::Binary(op, left, right) if op == "&&" || op == "||" => {
                let a = self.value(left)?;
                let before = self.snapshot_moved();
                let b = self.value(right)?;
                let right_state = self.snapshot_moved();
                self.merge_moved(&before, vec![(right_state, false)], Some(before.clone()));
                binary_type(op, &a, &b, e.pos)?
            }
            ExprKind::Binary(op, left, right) => {
                // Array + array = concat (same element type).
                let a = self.value(left)?;
                if op == "+" {
                    if let Array(item) = &a {
                        let want = a.clone();
                        let got = self.value_expected(right, Some(&want))?;
                        if got == want {
                            let _ = item;
                            Array(Box::new(match &a { Array(i) => (**i).clone(), _ => unreachable!() }))
                        } else {
                            return Err(Error::new(right.pos, "E213", format!("cannot apply '+' to {a} and {got}")));
                        }
                    } else {
                        let b = self.value(right)?;
                        binary_type(op, &a, &b, e.pos)?
                    }
                } else {
                    let b = self.value(right)?;
                    binary_type(op, &a, &b, e.pos)?
                }
            }
            ExprKind::Choose(cond, yes, no) => {
                { let got = self.value(cond)?; self.expect(cond.pos, "ternary condition", &Bool, got)?; }
                // Each branch starts from the entry ownership state
                // and the two end states merge, exactly like if/else.
                // Branches re-checked below for an optional/empty
                // type restart from the entry state too, so a move
                // in a branch is never counted twice.
                let before = self.snapshot_moved();
                // An empty literal branch takes the other branch's type.
                if empty_literal(yes) && !empty_literal(no) {
                    let ty = self.value(no)?;
                    let no_state = self.snapshot_moved();
                    self.restore_moved(before.clone());
                    let got = self.value_expected(yes, Some(&ty))?;
                    self.expect(yes.pos, "ternary branches", &ty, got.clone())?;
                    let yes_state = self.snapshot_moved();
                    self.merge_moved(&before, vec![(yes_state, false), (no_state, false)], None);
                    ty
                } else if is_none_expr(yes) && !is_none_expr(no) {
                    let ty = self.value(no)?;
                    let want = Optional(Box::new(ty.clone()));
                    // Re-check no-branch as optional so emit wraps it.
                    self.restore_moved(before.clone());
                    let got = self.value_expected(no, Some(&want))?;
                    self.expect(no.pos, "ternary branches", &want, got.clone())?;
                    let no_state = self.snapshot_moved();
                    self.types.expr.insert((self.current_fn.to_string(), yes.pos), want.clone());
                    self.merge_moved(&before, vec![(before.clone(), false), (no_state, false)], None);
                    want
                } else {
                    let ty = self.value(yes)?;
                    let yes_state = self.snapshot_moved();
                    if is_none_expr(no) {
                        let want = Optional(Box::new(ty));
                        self.restore_moved(before.clone());
                        let got = self.value_expected(yes, Some(&want))?;
                        self.expect(yes.pos, "ternary branches", &want, got.clone())?;
                        let yes_state = self.snapshot_moved();
                        self.types.expr.insert((self.current_fn.to_string(), no.pos), want.clone());
                        self.merge_moved(&before, vec![(yes_state, false), (before.clone(), false)], None);
                        want
                    } else {
                        self.restore_moved(before.clone());
                        let got = self.value_expected(no, Some(&ty))?;
                        let no_state = self.snapshot_moved();
                        if got == ty {
                            self.merge_moved(&before, vec![(yes_state, false), (no_state, false)], None);
                            ty
                        } else if let Optional(inner) = &got {
                            if **inner == ty {
                                let want = got.clone();
                                self.restore_moved(before.clone());
                                let got_yes = self.value_expected(yes, Some(&want))?;
                                self.expect(yes.pos, "ternary branches", &want, got_yes.clone())?;
                                let yes_state = self.snapshot_moved();
                                self.merge_moved(&before, vec![(yes_state, false), (no_state, false)], None);
                                want
                            } else {
                                return Err(Error::new(no.pos, "E211", format!("ternary branches: expected {ty}, got {got}")));
                            }
                        } else {
                            return Err(Error::new(no.pos, "E211", format!("ternary branches: expected {ty}, got {got}")));
                        }
                    }
                }
            }
            ExprKind::Reduce(op, projection, name, source, predicate) => {
                if !matches!(op.as_str(), "sum" | "min" | "max") {
                    return Err(Error::new(
                        e.pos,
                        "E206",
                        format!("unknown reduction '{op}'"),
                    ));
                }
                let projected = self.iteration(e.pos, name, source, |scope| {
                    if let Some(test) = predicate {
                        { let got = scope.value(test)?; scope.expect(test.pos, "reduction filter", &Bool, got)?; }
                    }
                    let ty = scope.value(projection)?;
                    if !matches!(ty, Int | Float) {
                        return Err(Error::new(
                            projection.pos,
                            "E211",
                            format!("reduction value: expected int or float, got {ty}"),
                        ));
                    }
                    Ok((ty, false))
                })?;
                projected
            }
            ExprKind::Call(name, args) => self.call(e.pos, name, args)?,
            ExprKind::CallExpr(callee, args) => {
                let callee_ty = self.value(callee)?;
                let Func(params, ret) = &callee_ty else {
                    return Err(Error::new(callee.pos, "E206", format!("cannot call {callee_ty}; only a function value")));
                };
                let (params, ret) = (params.clone(), (**ret).clone());
                if args.len() != params.len() {
                    return Err(Error::new(e.pos, "E207", format!("function value expects {} arguments, got {}", params.len(), args.len())));
                }
                for (arg, want) in args.iter().zip(&params) {
                    if matches!(arg.kind, ExprKind::Spread(_)) {
                        return Err(Error::new(arg.pos, "E207", "spread is not supported when calling a function value"));
                    }
                    let got = self.value_expected(arg, Some(want))?;
                    self.expect(arg.pos, "argument", want, got.clone())?;
                }
                ret
            }
            ExprKind::MethodCall(object, method, args, optional) => {
                let object_ty = self.value(object)?;
                let (record, wrap_optional) = match (&object_ty, optional) {
                    (Record(name), false) => (name.clone(), false),
                    (Optional(inner), true) => match &**inner {
                        Record(name) => (name.clone(), true),
                        ty => return Err(Error::new(object.pos, "E217", format!("?.{method} needs an optional record, got {ty}?"))),
                    },
                    (ty, true) => return Err(Error::new(object.pos, "E217", format!("?.{method} needs an optional record, got {ty}"))),
                    (ty, false) => return Err(Error::new(object.pos, "E217", format!("cannot call method '.{method}' on {ty}"))),
                };
                if let Some(("Future", type_args)) = split_mangled(&record) {
                    if type_args.len() == 1 {
                        // Non-blocking scheduler surface: poll or
                        // bounded-wait instead of blocking in await.
                        let ret = match method.as_str() {
                            "ready" => {
                                if !args.is_empty() {
                                    return Err(Error::new(e.pos, "E207", "ready expects 0 arguments"));
                                }
                                Bool
                            }
                            "wait" => {
                                if args.len() != 1 {
                                    return Err(Error::new(e.pos, "E207", "wait expects 1 argument (timeout_ms)"));
                                }
                                let got = self.value(&args[0])?;
                                self.expect(args[0].pos, "wait", &Int, got)?;
                                Bool
                            }
                            _ => {
                                return Err(Error::new(
                                    e.pos,
                                    "E217",
                                    format!("Future has no method '{method}' (methods: ready, wait; use await for the value)"),
                                ))
                            }
                        };
                        if wrap_optional && ret == Void {
                            return Err(Error::new(e.pos, "E212", "optional method call cannot return void"));
                        }
                        // ?. on an optional container wraps the
                        // result like ?. on an optional record;
                        // an already-optional result stays flat.
                        let ret = if wrap_optional {
                            match ret {
                                // try_recv/recv_timeout of an
                                // optional element flatten.
                                Optional(inner)
                                    if matches!(*inner, Optional(_)) =>
                                {
                                    *inner
                                }
                                Optional(_) => ret,
                                _ => Optional(Box::new(ret)),
                            }
                        } else {
                            ret
                        };
                        self.types
                            .expr
                            .insert((self.current_fn.to_string(), e.pos), ret.clone());
                        return Ok(ret);
                    }
                }
                if let Some(("Channel", type_args)) = split_mangled(&record) {
                    if type_args.len() == 1 {
                        let item = type_args[0].clone();
                        let ret = match method.as_str() {
                            "send" => {
                                if args.len() != 1 {
                                    return Err(Error::new(e.pos, "E207", "send expects 1 argument"));
                                }
                                let got = self.value_expected(&args[0], Some(&item))?;
                                self.expect(args[0].pos, "send", &item, got.clone())?;
                                Void
                            }
                            "recv" => {
                                if !args.is_empty() {
                                    return Err(Error::new(e.pos, "E207", "recv expects 0 arguments"));
                                }
                                item
                            }
                            // Non-blocking scheduler surface:
                            // try_recv/recv_timeout yield none on
                            // empty/timeout instead of blocking;
                            // recv_timeout still throws on a
                            // closed, drained channel like recv.
                            "try_recv" => {
                                if !args.is_empty() {
                                    return Err(Error::new(e.pos, "E207", "try_recv expects 0 arguments"));
                                }
                                Optional(Box::new(item))
                            }
                            "recv_timeout" => {
                                if args.len() != 1 {
                                    return Err(Error::new(e.pos, "E207", "recv_timeout expects 1 argument (timeout_ms)"));
                                }
                                let got = self.value(&args[0])?;
                                self.expect(args[0].pos, "recv_timeout", &Int, got)?;
                                Optional(Box::new(item))
                            }
                            "len" => {
                                if !args.is_empty() {
                                    return Err(Error::new(e.pos, "E207", "len expects 0 arguments"));
                                }
                                Int
                            }
                            "close" => Void,
                            _ => {
                                return Err(Error::new(
                                    e.pos,
                                    "E217",
                                    format!("Channel has no method '{method}' (methods: send, recv, try_recv, recv_timeout, len, close)"),
                                ))
                            }
                        };
                        if wrap_optional && ret == Void {
                            return Err(Error::new(e.pos, "E212", "optional method call cannot return void"));
                        }
                        let ret = if wrap_optional {
                            match ret {
                                // try_recv/recv_timeout of an
                                // optional element flatten.
                                Optional(inner)
                                    if matches!(*inner, Optional(_)) =>
                                {
                                    *inner
                                }
                                Optional(_) => ret,
                                _ => Optional(Box::new(ret)),
                            }
                        } else {
                            ret
                        };
                        self.types
                            .expr
                            .insert((self.current_fn.to_string(), e.pos), ret.clone());
                        return Ok(ret);
                    }
                }
                let full = format!("{record}.{method}");
                let Some(&i) = self.ids.get(full.as_str()) else {
                    // Generic instantiation not expanded yet: answer
                    // from the template method, substituted.
                    if let Some((base, type_args)) = split_mangled(&record) {
                        let template_full = format!("{base}.{method}");
                        if let (Some(&ti), Some(template)) = (
                            self.ids.get(template_full.as_str()),
                            self.records.get(base),
                        ) {
                            if template.type_params.len() == type_args.len() {
                                for arg in args {
                                    self.value(arg)?;
                                }
                                let map: HashMap<String, Type> = template
                                    .type_params
                                    .iter()
                                    .cloned()
                                    .zip(type_args.iter().cloned())
                                    .collect();
                                let ret =
                                    self.types.ret[template_full.as_str()].clone();
                                let _ = ti;
                                let ret = subst_type(&ret, &map);
                                return Ok(if wrap_optional {
                                    Optional(Box::new(ret))
                                } else {
                                    ret
                                });
                            }
                        }
                    }
                    let decl = &self.records[record.as_str()];
                    return Err(Error::new(e.pos, "E217", format!(
                        "record '{record}' has no method '{method}' (methods: {})",
                        if decl.methods.is_empty() { "none".into() } else { decl.methods.join(", ") }
                    )));
                };
                let ret = if !self.program[i].type_params.is_empty() {
                    self.generic_call(e.pos, i, args, None, Some(object), Some(method))?
                } else {
                    self.call_user(e.pos, i, args, Some(object))?
                };
                if record == "HttpRouter" && method == "add" {
                    if let (Some(path), Some(handler)) =
                        (RaceWalk::path_of(object), args.last())
                    {
                        let root =
                            path.split('.').next().unwrap_or("");
                        let binding = self.fn_binding_of(handler);
                        self.store_closure_binding(
                            &format!("{root}.*"),
                            binding,
                        );
                    }
                }
                if wrap_optional {
                    if ret == Void {
                        return Err(Error::new(e.pos, "E212", "optional method call cannot return void"));
                    }
                    Optional(Box::new(ret))
                } else { ret }
            }
        };
        self.types.expr.insert((self.current_fn.to_string(), e.pos), ty.clone());
        Ok(ty)
    }


    /// The lambdas/named functions an expression value may be,
    /// for the spawn data-race check.
    fn fn_binding_of(&self, e: &Expr) -> Vec<Option<String>> {
        match &e.kind {
            ExprKind::Var(name) if name.starts_with("__lambda_") => {
                vec![Some(name.clone())]
            }
            ExprKind::Var(name)
                if !self.locals.contains_key(name.as_str())
                    && self.ids.contains_key(name.as_str()) =>
            {
                vec![Some(name.clone())]
            }
            ExprKind::Var(name) => self
                .closure_vars
                .get(name)
                .cloned()
                .unwrap_or_else(|| vec![None]),
            // A closure chosen by a ternary is one of the two
            // branch closures; both are checked.
            ExprKind::Choose(_, yes, no) => {
                let mut out = self.fn_binding_of(yes);
                for item in self.fn_binding_of(no) {
                    if !out.contains(&item) {
                        out.push(item);
                    }
                }
                out
            }
            ExprKind::Index(container, _) => {
                self.fn_element_binding_of(container)
            }
            ExprKind::Field(inner, field)
            | ExprKind::OptField(inner, field) => {
                if let ExprKind::Record(_, fields) = &inner.kind {
                    for (name, value) in fields {
                        if name == field {
                            return self.fn_binding_of(value);
                        }
                    }
                }
                match RaceWalk::path_of(e) {
                    Some(path) => self
                        .closure_vars
                        .get(&path)
                        .cloned()
                        .unwrap_or_else(|| vec![None]),
                    None => vec![None],
                }
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                self.fn_binding_of(inner)
            }
            _ => match RaceWalk::path_of(e) {
                Some(path) => self
                    .closure_vars
                    .get(&path)
                    .cloned()
                    .unwrap_or_else(|| vec![None]),
                None => vec![None],
            },
        }
    }

    /// Bindings of the elements of a container expression,
    /// mirroring RaceWalk::element_binding_of.
    fn fn_element_binding_of(&self, e: &Expr) -> Vec<Option<String>> {
        let union = |mut out: Vec<Option<String>>,
                     items: Vec<Option<String>>| {
            for item in items {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
            out
        };
        match &e.kind {
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                let mut out = Vec::new();
                for item in items {
                    out = union(out, self.fn_binding_of(item));
                }
                if out.is_empty() { vec![None] } else { out }
            }
            ExprKind::Map(entries) => {
                let mut out = Vec::new();
                for (_, value) in entries {
                    out = union(out, self.fn_binding_of(value));
                }
                if out.is_empty() { vec![None] } else { out }
            }
            ExprKind::Choose(_, yes, no) => union(
                self.fn_element_binding_of(yes),
                self.fn_element_binding_of(no),
            ),
            ExprKind::Call(name, args)
                if name == "append"
                    && args.len() == 2
                    && !self.ids.contains_key(name.as_str())
                    && !self.locals.contains_key(name.as_str()) =>
            {
                union(
                    self.fn_element_binding_of(&args[0]),
                    self.fn_binding_of(&args[1]),
                )
            }
            ExprKind::Call(name, args)
                if name == "concat"
                    && args.len() == 2
                    && !self.ids.contains_key(name.as_str())
                    && !self.locals.contains_key(name.as_str()) =>
            {
                union(
                    self.fn_element_binding_of(&args[0]),
                    self.fn_element_binding_of(&args[1]),
                )
            }
            ExprKind::Move(inner) | ExprKind::Borrow(inner) => {
                self.fn_element_binding_of(inner)
            }
            _ => match RaceWalk::path_of(e) {
                Some(path) => self
                    .closure_vars
                    .get(&format!("{path}.*"))
                    .cloned()
                    .unwrap_or_else(|| vec![None]),
                None => vec![None],
            },
        }
    }

    fn store_closure_binding(
        &mut self,
        path: &str,
        binding: Vec<Option<String>>,
    ) {
        let entry =
            self.closure_vars.entry(path.to_string()).or_default();
        for item in binding {
            if !entry.contains(&item) {
                entry.push(item);
            }
        }
    }

    /// Track handlers stored inside a container literal
    /// bound to `path`, by path ("jobs.*", "h.cb"), so a
    /// later spawn/call of the stored handler is checked
    /// like a plain closure variable.
    fn store_closure_container(&mut self, path: &str, e: &Expr) {
        match &e.kind {
            ExprKind::Record(_, fields) => {
                for (field, value) in fields {
                    self.store_closure_value(
                        &format!("{path}.{field}"),
                        value,
                    );
                }
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                for item in items {
                    self.store_closure_value(
                        &format!("{path}.*"),
                        item,
                    );
                }
            }
            ExprKind::Map(entries) => {
                for (_, value) in entries {
                    self.store_closure_value(
                        &format!("{path}.*"),
                        value,
                    );
                }
            }
            _ => {}
        }
    }

    fn store_closure_value(&mut self, path: &str, e: &Expr) {
        let ty = self
            .types
            .expr
            .get(&(self.current_fn.to_string(), e.pos));
        if matches!(ty, Some(Type::Func(..)))
            || matches!(&e.kind, ExprKind::Var(n)
                if n.starts_with("__lambda_"))
            || RaceWalk::path_of(e)
                .is_some_and(|p| self.closure_vars.contains_key(&p))
        {
            let binding = self.fn_binding_of(e);
            self.store_closure_binding(path, binding);
        }
        self.store_closure_container(path, e);
        self.store_closure_append_bindings(path, e);
    }

    fn store_closure_append_bindings(&mut self, path: &str, e: &Expr) {
        if let ExprKind::Call(name, args) = &e.kind {
            if (name == "append" || name == "concat")
                && args.len() == 2
                && !self.ids.contains_key(name.as_str())
                && !self.locals.contains_key(name.as_str())
            {
                let binding = self.fn_element_binding_of(e);
                if binding.iter().any(|item| item.is_some()) {
                    self.store_closure_binding(
                        &format!("{path}.*"),
                        binding,
                    );
                }
            }
        }
    }

    /// Reject a spawn closure that writes a captured variable.
    fn check_spawn_race(&mut self, pos: usize, arg: &Expr) -> Result<(), Error> {
        let _ = pos;
        if let ExprKind::Var(name) = &arg.kind {
            if name.starts_with("__lambda_") {
                return self.check_spawn_lambda(name);
            }
            if !self.locals.contains_key(name.as_str())
                && self.ids.contains_key(name.as_str())
            {
                return Ok(());
            }
        }
        // A closure variable, a handler stored in a
        // container, or a closure chosen by a ternary: every
        // lambda it may hold is checked.
        let bindings = self.fn_binding_of(arg);
        for binding in bindings {
            match binding {
                Some(fname) if fname.starts_with("__lambda_") => {
                    self.check_spawn_lambda(&fname)?;
                }
                Some(_) => {}
                None => return Err(race_unknown_error(arg.pos)),
            }
        }
        Ok(())
    }

    fn check_spawn_lambda(&mut self, lambda_name: &str) -> Result<(), Error> {
        let Some(&index) = self.ids.get(lambda_name) else {
            return Ok(());
        };
        let lambda = &self.program[index];
        let mut capture_types: HashMap<String, Type> = HashMap::new();
        if let Some(captures) = self.types.captures.get(lambda_name) {
            for (name, ty) in captures {
                capture_types.insert(name.clone(), ty.clone());
            }
        }
        for free in free_vars(lambda, self.program, self.ids) {
            if let Some(ty) = self.locals.get(&free) {
                capture_types.entry(free).or_insert_with(|| ty.clone());
            }
        }
        let ctx = RaceCtx {
            program: self.program,
            ids: self.ids,
            records: self.records,
            summaries: self.summaries,
            captures: &self.types.captures,
            closure_env: &self.types.closure_env,
        };
        let mut walk = RaceWalk::new(&ctx, RaceMode::Spawn);
        walk.closures = self.closure_vars.clone();
        walk.visiting = vec![lambda_name.to_string()];
        for (name, ty) in &capture_types {
            walk.taint.insert(name.clone(), name.clone());
            walk.types.insert(name.clone(), ty.clone());
        }
        for (param, ty) in &lambda.args {
            walk.bind(param, Some(ty.clone()));
        }
        walk.block(&lambda.body)
    }

    /// Reject passing a local variable to an async function
    /// that writes through that parameter: the worker thread
    /// would race with the caller.
    fn check_async_race(
        &self,
        pos: usize,
        f: &Function,
        args: &[Expr],
        self_arg: Option<&Expr>,
    ) -> Result<(), Error> {
        let Some(summary) = self.summaries.get(&f.name) else {
            return Ok(());
        };
        let check = |index: usize, arg: &Expr| -> Result<(), Error> {
            if !summary.mutated.contains(&index) {
                return Ok(());
            }
            if let Some(path) = RaceWalk::path_of(arg) {
                let root = path.split('.').next().unwrap_or("");
                if self.locals.contains_key(root) {
                    return Err(Error::new(
                        pos,
                        "E233",
                        format!(
                            "data race: '{root}' is passed to async function '{}' which writes it; send the value through a channel or return it from the async function instead",
                            f.name
                        ),
                    ));
                }
            }
            Ok(())
        };
        if let Some(receiver) = self_arg {
            check(0, receiver)?;
        }
        let offset = usize::from(self_arg.is_some());
        for (i, arg) in args.iter().enumerate() {
            if matches!(arg.kind, ExprKind::Spread(_)) {
                continue;
            }
            check(i + offset, arg)?;
        }
        Ok(())
    }

    // User function / method call with defaults, rest and spread.
    // `self_arg` is the already-checked receiver for methods.
    fn call_user(
        &mut self,
        pos: usize,
        index: usize,
        args: &'a [Expr],
        self_arg: Option<&'a Expr>,
    ) -> Result<Type, Error> {
        let f = &self.program[index];
        self.charge_callee(pos, f)?;
        let signature = self.signatures[f.name.as_str()].clone();
        let skip = usize::from(self_arg.is_some());
        let params = &signature[skip..];
        let defaults = &f.defaults[skip.min(f.defaults.len())..];
        let required = params.iter().enumerate()
            .filter(|(i, _)| defaults.get(*i).is_none_or(|d| d.is_none()))
            .count()
            - usize::from(f.variadic);
        let fixed = params.len() - usize::from(f.variadic);
        let has_spread = args.iter().any(|a| matches!(a.kind, ExprKind::Spread(_)));
        if has_spread && !f.variadic {
            // Spread of an array literal expands statically.
            let expanded: usize = args.iter().map(|a| match &a.kind {
                ExprKind::Spread(inner) => match &inner.kind {
                    ExprKind::Array(items) => items.len(),
                    _ => usize::MAX / 2,
                },
                _ => 1,
            }).sum();
            if expanded > params.len() {
                return Err(Error::new(pos, "E207", format!(
                    "'{}' expects at most {} arguments; spread of a non-literal array needs a rest parameter ...args",
                    f.name, params.len()
                )));
            }
        }
        if !has_spread {
            if args.len() < required || (!f.variadic && args.len() > params.len()) {
                let want = if f.variadic {
                    format!("at least {required}")
                } else if required == params.len() {
                    params.len().to_string()
                } else {
                    format!("{required} to {}", params.len())
                };
                return Err(Error::new(pos, "E207", format!("'{}' expects {want} arguments, got {}", f.name, args.len())));
            }
        }
        let mut param_index = 0usize;
        for arg in args {
            if let ExprKind::Spread(inner) = &arg.kind {
                if f.variadic && param_index >= fixed {
                    let want = params[fixed].clone();
                    let got = self.value_expected(inner, Some(&want))?;
                    self.expect(inner.pos, "spread argument", &want, got.clone())?;
                    self.types.expr.insert((self.current_fn.to_string(), arg.pos), want);
                    param_index = fixed + 1;
                } else if let ExprKind::Array(items) = &inner.kind {
                    for item in items {
                        if param_index >= params.len() {
                            return Err(Error::new(item.pos, "E207", format!("too many arguments for '{}'", f.name)));
                        }
                        let want = params[param_index].clone();
                        let got = self.value_expected(item, Some(&want))?;
                        self.expect(item.pos, "argument", &want, got.clone())?;
                        param_index += 1;
                    }
                    self.types.expr.insert((self.current_fn.to_string(), arg.pos), Type::Array(Box::new(
                        match &params[param_index.saturating_sub(1).min(params.len() - 1)] {
                            t => t.clone(),
                        },
                    )));
                } else {
                    return Err(Error::new(arg.pos, "E207", "spread of a non-literal array needs a rest parameter ...args"));
                }
                continue;
            }
            if param_index < fixed {
                let want = params[param_index].clone();
                let got = self.value_expected(arg, Some(&want))?;
                self.expect(arg.pos, &format!("argument '{}'", f.args[skip + param_index].0), &want, got.clone())?;
                param_index += 1;
            } else if f.variadic {
                let Type::Array(item) = &params[fixed] else { unreachable!() };
                let want = (**item).clone();
                let got = self.value_expected(arg, Some(&want))?;
                self.expect(arg.pos, "rest argument", &want, got.clone())?;
                param_index += 1;
            } else {
                return Err(Error::new(arg.pos, "E207", format!("too many arguments for '{}'", f.name)));
            }
        }
        if param_index < required {
            return Err(Error::new(pos, "E207", format!("'{}' expects at least {required} arguments", f.name)));
        }
        if f.is_async {
            self.check_async_race(pos, f, args, self_arg)?;
        }
        let ret = self.types.ret[f.name.as_str()].clone();
        Ok(if f.is_async {
            Type::Record(mangle("Future", &[ret]))
        } else {
            ret
        })
    }


    // Call to a generic template: infer type arguments from the
    // argument types (or take explicit ones), record the instantiation
    // for the expansion wrapper, and return the substituted type.
    // `rewrite` is what the call site becomes: the mangled function
    // name, or the mangled method name for a method call.
    fn generic_call(
        &mut self,
        pos: usize,
        index: usize,
        args: &'a [Expr],
        explicit: Option<Vec<Type>>,
        self_arg: Option<&'a Expr>,
        method: Option<&str>,
    ) -> Result<Type, Error> {
        let f = &self.program[index];
        self.charge_callee(pos, f)?;
        let signature = self.signatures[f.name.as_str()].clone();
        let skip = usize::from(self_arg.is_some());
        let params = &signature[skip..];
        let defaults = &f.defaults[skip.min(f.defaults.len())..];
        let required = params
            .iter()
            .enumerate()
            .filter(|(i, _)| defaults.get(*i).is_none_or(|d| d.is_none()))
            .count()
            - usize::from(f.variadic);
        if args.len() < required || (!f.variadic && args.len() > params.len()) {
            return Err(Error::new(
                pos,
                "E207",
                format!(
                    "'{}' expects {} arguments, got {}",
                    f.name,
                    params.len(),
                    args.len()
                ),
            ));
        }
        let mut map: HashMap<String, Type> = HashMap::new();
        if let Some(explicit) = &explicit {
            if explicit.len() != f.type_params.len() {
                return Err(Error::new(
                    pos,
                    "E216",
                    format!(
                        "'{}' takes {} type argument(s), got {}",
                        f.name,
                        f.type_params.len(),
                        explicit.len()
                    ),
                ));
            }
            for (param, ty) in f.type_params.iter().zip(explicit) {
                map.insert(param.clone(), ty.clone());
            }
        }
        let fixed = params.len() - usize::from(f.variadic);
        for (i, arg) in args.iter().enumerate() {
            if matches!(arg.kind, ExprKind::Spread(_)) {
                return Err(Error::new(
                    arg.pos,
                    "E207",
                    "spread is not supported in a generic call; pass arguments one by one",
                ));
            }
            let pattern = if i < fixed {
                params[i].clone()
            } else {
                match &params[fixed] {
                    Type::Array(item) => (**item).clone(),
                    other => other.clone(),
                }
            };
            if explicit.is_some() {
                let want = subst_type(&pattern, &map);
                let got = self.value_expected(arg, Some(&want))?;
                self.expect(arg.pos, "argument", &want, got.clone())?;
            } else {
                let got = self.value(arg)?;
                unify(&pattern, &got, &f.type_params, &mut map, arg.pos)?;
            }
        }
        let mut type_args = Vec::new();
        for param in &f.type_params {
            match map.get(param) {
                Some(ty) => type_args.push(ty.clone()),
                None => {
                    return Err(Error::new(
                        pos,
                        "E216",
                        format!(
                            "cannot infer type parameter {param} of '{}'; write {}[{}](...)",
                            f.name,
                            f.name,
                            f.type_params.join(", ")
                        ),
                    ))
                }
            }
        }
        // Verify every argument against the substituted signature.
        for (i, arg) in args.iter().enumerate() {
            let pattern = if i < fixed {
                params[i].clone()
            } else {
                match &params[fixed] {
                    Type::Array(item) => (**item).clone(),
                    other => other.clone(),
                }
            };
            let want = subst_type(&pattern, &map);
            let got = self.types.expr[&(self.current_fn.to_string(), arg.pos)].clone();
            self.expect(arg.pos, "argument", &want, got.clone())?;
        }
        if f.is_async {
            self.check_async_race(pos, f, args, self_arg)?;
        }
        if !generic_args_converge(&type_args) {
            return Err(generic_convergence_error(pos));
        }
        let rewrite = match method {
            Some(method) => mangle(method, &type_args),
            None => mangle(&f.name, &type_args),
        };
        self.types.generic_calls.insert((self.current_fn.to_string(), pos), rewrite);
        self.types
            .generic_insts
            .push((f.name.clone(), type_args));
        let ret = self.types.ret[f.name.as_str()].clone();
        let ret = subst_type(&ret, &map);
        Ok(if f.is_async {
            Type::Record(mangle("Future", &[ret]))
        } else {
            ret
        })
    }

    fn call(&mut self, pos: usize, name: &str, args: &'a [Expr]) -> Result<Type, Error> {
        let effect = if self.strict {
            builtin_effect_strict(name)
        } else {
            builtin_effect(name)
        };
        // A user function may reuse a builtin's name; then the
        // call is the user's, charged through charge_callee.
        // A local or parameter binding shadows the builtin the
        // same way: chr(66) under `let chr = fn...` calls the
        // local, and charges no builtin effect.
        if let Some(effect) = effect {
            if !self.ids.contains_key(name)
                && !self.locals.contains_key(name)
            {
                self.check_effect(pos, effect, name)?;
            }
        }
        use Type::*;
        let arity = |expected: &str| {
            let noun = if expected == "1" {
                "argument"
            } else {
                "arguments"
            };
            Error::new(
                pos,
                "E207",
                format!("'{name}' expects {expected} {noun}, got {}", args.len()),
            )
        };
        // A bound local or parameter wins over every other
        // meaning of the name (builtin, constructor, spawn/
        // channel/select_recv): a fn-typed binding is called
        // through the value, any other binding is not callable
        // at all. Core builtins cannot be bound (bind rejects
        // them), and a binding cannot shadow a user function,
        // record, const, or extern (bind rejects those too),
        // so this never steals a declared call.
        {
            if let Some(ty) = self.locals.get(name).cloned() {
                let Func(params, ret) = &ty else {
                    return Err(Error::new(
                        pos,
                        "E206",
                        format!("cannot call {ty}; only a function value"),
                    ));
                };
                let (params, ret) = (params.clone(), (**ret).clone());
                if args.len() != params.len() {
                    return Err(arity(&params.len().to_string()));
                }
                for (arg, want) in args.iter().zip(&params) {
                    let got = self.value_expected(arg, Some(want))?;
                    self.expect(arg.pos, "argument", want, got)?;
                }
                self.types
                    .local_calls
                    .insert((self.current_fn.to_string(), pos), ty);
                return Ok(ret);
            }
        }
        if name == "spawn" && !self.locals.contains_key(name) {
            if args.len() != 1 {
                return Err(arity("1"));
            }
            if matches!(&args[0].kind, ExprKind::Var(n)
                if n.starts_with("__lambda_"))
            {
                self.check_spawn_race(pos, &args[0])?;
            }
            let got = self.value(&args[0])?;
            return match got {
                Type::Func(params, ret) if params.is_empty() => {
                    self.check_spawn_race(pos, &args[0])?;
                    self.types
                        .spawn_sites
                        .insert((self.current_fn.to_string(), pos), (*ret).clone());
                    Ok(Type::Record(mangle("Future", &[*ret])))
                }
                other => Err(Error::new(
                    args[0].pos,
                    "E211",
                    format!("spawn needs a fn() -> T closure, got {other}"),
                )),
            };
        }
        if let Some((base, type_args)) = split_mangled(name) {
            if base == "channel" && type_args.len() == 1 && args.is_empty() {
                return Ok(Type::Record(mangle("Channel", &type_args)));
            }
        }
        if name == "channel" && !self.locals.contains_key(name) {
            return Err(Error::new(
                pos,
                "E211",
                "channel needs a type argument, as in channel[int]()",
            ));
        }
        if name == "select_recv" && !self.locals.contains_key(name)
            && !self.ids.contains_key(name)
        {
            // select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?):
            // wait on several same-element channels at once. The
            // index names the channel a value came from, -1 with
            // none is a timeout, and every channel closed and
            // drained throws like recv. timeout 0 polls, <0 waits
            // forever, matching recv_timeout.
            if args.len() < 2 {
                return Err(Error::new(
                    pos,
                    "E207",
                    "select_recv expects at least 1 channel and a timeout_ms, as in select_recv(a, b, 100)",
                ));
            }
            let mut item: Option<Type> = None;
            for arg in &args[..args.len() - 1] {
                let got = self.value(arg)?;
                let elem = match &got {
                    Type::Record(record) => match split_mangled(record) {
                        Some(("Channel", type_args)) if type_args.len() == 1 => {
                            type_args[0].clone()
                        }
                        _ => {
                            return Err(Error::new(
                                arg.pos,
                                "E211",
                                format!("select_recv needs Channel[T] arguments, got {got}"),
                            ))
                        }
                    },
                    _ => {
                        return Err(Error::new(
                            arg.pos,
                            "E211",
                            format!("select_recv needs Channel[T] arguments, got {got}"),
                        ))
                    }
                };
                match &item {
                    None => item = Some(elem),
                    Some(want) if *want != elem => {
                        return Err(Error::new(
                            arg.pos,
                            "E211",
                            format!(
                                "select_recv channels must share one element type, got Channel[{want}] and Channel[{elem}]"
                            ),
                        ))
                    }
                    _ => {}
                }
            }
            let timeout = &args[args.len() - 1];
            let got = self.value(timeout)?;
            self.expect(timeout.pos, "select_recv timeout_ms", &Int, got)?;
            return Ok(Tuple(vec![
                Int,
                Optional(Box::new(item.expect("at least one channel"))),
            ]));
        }
        if let Some(&i) = self.ids.get(name) {
            if self.program[i].type_params.is_empty() {
                return self.call_user(pos, i, args, None);
            }
        }
        if name == "spawn" && !self.locals.contains_key(name) {
            if args.len() != 1 {
                return Err(arity("1"));
            }
            let got = self.value(&args[0])?;
            return match got {
                Type::Func(params, ret) if params.is_empty() => {
                    self.types
                        .spawn_sites
                        .insert((self.current_fn.to_string(), pos), (*ret).clone());
                    Ok(Type::Record(mangle("Future", &[*ret])))
                }
                other => Err(Error::new(
                    args[0].pos,
                    "E211",
                    format!("spawn needs a fn() -> T closure, got {other}"),
                )),
            };
        }
        if let Some((base, type_args)) = split_mangled(name) {
            if base == "channel" && type_args.len() == 1 && args.is_empty() {
                return Ok(Type::Record(mangle("Channel", &type_args)));
            }
        }
        if name == "channel" && !self.locals.contains_key(name) {
            return Err(Error::new(
                pos,
                "E211",
                "channel needs a type argument, as in channel[int]()",
            ));
        }
        if let Some(&i) = self.ids.get(name) {
            if self.program[i].type_params.is_empty() {
                return self.call_user(pos, i, args, None);
            }
        }
        if let Some((base, type_args)) = split_mangled(name) {
            if let Some(&i) = self.ids.get(base) {
                if !self.program[i].type_params.is_empty() {
                    return self.generic_call(pos, i, args, Some(type_args), None, None);
                }
            }
        }
        if let Some(&i) = self.ids.get(name) {
            if !self.program[i].type_params.is_empty() {
                return self.generic_call(pos, i, args, None, None, None);
            }
            return self.call_user(pos, i, args, None);
        }
        if let Some(decl) = self.externs.get(name) {
            if self.strict {
                // Native code can do anything; strict mode
                // charges it as `process`.
                self.check_effect(pos, "process", name)?;
            }
            let fixed = if decl.variadic {
                decl.args.len().saturating_sub(1)
            } else {
                decl.args.len()
            };
            if (!decl.variadic && args.len() != fixed)
                || (decl.variadic && args.len() < fixed)
            {
                return Err(arity(&fixed.to_string()));
            }
            for ((param, want), arg) in decl.args.iter().take(fixed).zip(args) {
                let got = self.value_expected(arg, Some(want))?;
                self.expect(arg.pos, &format!("argument '{param}'"), want, got.clone())?;
            }
            for arg in &args[fixed.min(args.len())..] {
                let got = self.value(arg)?;
                if !matches!(got, Int | Float | Bool | Str | Ptr(_)) {
                    return Err(Error::new(
                        arg.pos,
                        "E211",
                        format!("variadic FFI argument must be int, float, bool, str, or ptr, got {got}"),
                    ));
                }
            }
            return Ok(decl.ret.clone());
        }
        if matches!(name, "ok" | "err") && !self.locals.contains_key(name) {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            return Ok(if name == "ok" {
                Result(Box::new(ty), Box::new(Str))
            } else {
                Result(Box::new(Str), Box::new(ty))
            });
        }
        if name == "some" && !self.locals.contains_key(name) {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            return Ok(Optional(Box::new(ty)));
        }
        if !builtin(name) {
            // No local binding (handled above) and no declared
            // function or extern of this name.
            return Err(Error::new(
                pos,
                "E206",
                format!("unknown function '{name}'"),
            ));
        }
        if matches!(name, "fd_poll" | "fd_poll_write") {
            if args.len() != 2 {
                return Err(arity("2"));
            }
            let fds = Array(Box::new(Int));
            { let got = self.value_expected(&args[0], Some(&fds))?; self.expect(args[0].pos, name, &fds, got)?; }
            { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Int, got)?; }
            return Ok(Array(Box::new(Int)));
        }
        // zlib/gzip: compress(data[, level]), decompress(data[, max_output]).
        // Both return [bytes]: [result] on success, [] on any failure.
        // Defaults are level 6 and a 64 MiB output cap; pass the cap
        // explicitly for untrusted input (anti zip-bomb).
        if matches!(
            name,
            "zlib_compress" | "zlib_decompress" | "gzip_compress" | "gzip_decompress"
        ) {
            if args.len() != 1 && args.len() != 2 {
                return Err(arity("1 or 2"));
            }
            { let got = self.value(&args[0])?; self.expect(args[0].pos, name, &Bytes, got)?; }
            if args.len() == 2 {
                { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Int, got)?; }
            }
            return Ok(Array(Box::new(Bytes)));
        }
        // ---- 0.8 stdlib ----
        // ok(v) / err(e) without an expected result type.
        if matches!(name, "ok" | "err") {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            return Ok(if name == "ok" {
                Result(Box::new(ty), Box::new(Str))
            } else {
                Result(Box::new(Str), Box::new(ty))
            });
        }
        if name == "print" {
            if args.is_empty() { return Err(arity("at least 1")); }
            for arg in args { self.value(arg)?; }
            return Ok(Void);
        }
        if name == "assert" {
            if args.len() != 1 && args.len() != 2 { return Err(arity("1 or 2")); }
            { let got = self.value(&args[0])?; self.expect(args[0].pos, name, &Bool, got)?; }
            if args.len() == 2 { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Str, got)?; }
            return Ok(Void);
        }
        if name == "assert_eq" {
            if args.len() != 2 && args.len() != 3 { return Err(arity("2 or 3")); }
            let a = self.value(&args[0])?;
            let got = self.value_expected(&args[1], Some(&a))?;
            self.expect(args[1].pos, name, &a, got.clone())?;
            if args.len() == 3 { let got = self.value(&args[2])?; self.expect(args[2].pos, name, &Str, got)?; }
            return Ok(Void);
        }
        if name == "format" {
            if args.is_empty() { return Err(arity("at least 1")); }
            { let got = self.value(&args[0])?; self.expect(args[0].pos, name, &Str, got)?; }
            if !matches!(args[0].kind, ExprKind::Str(_)) {
                return Err(Error::new(args[0].pos, "E211", "format template must be a string literal; use \"${x}\" interpolation for dynamic text"));
            }
            for arg in &args[1..] { self.value(arg)?; }
            if let ExprKind::Str(template) = &args[0].kind {
                let mut rest = template.as_str();
                let mut auto = 0usize;
                while let Some(open) = rest.find('{') {
                    if rest[open..].starts_with("{{") { rest = &rest[open + 2..]; continue; }
                    let Some(close) = rest[open..].find('}') else {
                        return Err(Error::new(args[0].pos, "E211", "format template has an unclosed {"));
                    };
                    let inside = &rest[open + 1..open + close];
                    let index = if inside.is_empty() {
                        let i = auto; auto += 1; i
                    } else {
                        inside.parse::<usize>().map_err(|_| Error::new(
                            args[0].pos, "E211",
                            format!("format placeholder '{{{inside}}}' must be {{}} or {{0}}, {{1}}, ..."),
                        ))?
                    };
                    if index >= args.len() - 1 {
                        return Err(Error::new(args[0].pos, "E211", format!("format placeholder {index} has no argument")));
                    }
                    rest = &rest[open + close + 1..];
                }
            }
            return Ok(Str);
        }
        if name == "type_name" {
            if args.len() != 1 { return Err(arity("1")); }
            self.value(&args[0])?;
            return Ok(Str);
        }
        if name == "is_none" {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Optional(_) | Result(..)) {
                return Err(Error::new(args[0].pos, "E211", format!("is_none expects an optional or result, got {ty}")));
            }
            return Ok(Bool);
        }
        if name == "unwrap_or" {
            if args.len() != 2 { return Err(arity("2")); }
            let ty = self.value(&args[0])?;
            let inner = match &ty {
                Optional(inner) => (**inner).clone(),
                Result(ok, _) => (**ok).clone(),
                _ => return Err(Error::new(args[0].pos, "E211", format!("unwrap_or expects an optional or result, got {ty}"))),
            };
            let got = self.value_expected(&args[1], Some(&inner))?;
            self.expect(args[1].pos, name, &inner, got.clone())?;
            return Ok(inner);
        }
        // Regex: (pattern, text[, flags]) etc.
        if name.starts_with("regex_") {
            let (min, max, ret) = match name {
                "regex_match" => (2, 3, Bool),
                "regex_find" | "regex_split" => (2, 3, Array(Box::new(Str))),
                "regex_find_all" => (2, 3, Array(Box::new(Array(Box::new(Str))))),
                "regex_replace" => (3, 4, Str),
                "regex_valid" => (1, 2, Array(Box::new(Str))),
                _ => unreachable!(),
            };
            if args.len() < min || args.len() > max {
                return Err(arity(&format!("{min} to {max}")));
            }
            for arg in args { let got = self.value(arg)?; self.expect(arg.pos, name, &Str, got)?; }
            return Ok(ret);
        }
        if name == "split" {
            if args.len() != 2 { return Err(arity("2")); }
            for arg in args { let got = self.value(arg)?; self.expect(arg.pos, name, &Str, got)?; }
            return Ok(Array(Box::new(Str)));
        }
        if name == "join" {
            if args.len() != 2 { return Err(arity("2")); }
            let want = Array(Box::new(Str));
            { let got = self.value_expected(&args[0], Some(&want))?; self.expect(args[0].pos, name, &want, got)?; }
            { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Str, got)?; }
            return Ok(Str);
        }
        if matches!(name, "sort" | "reverse" | "unique" | "shuffle") {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            let Array(item) = &ty else {
                return Err(Error::new(args[0].pos, "E211", format!("'{name}' expects an array, got {ty}")));
            };
            if name == "sort" && !matches!(**item, Int | Float | Str | Bool | Enum(_)) {
                return Err(Error::new(args[0].pos, "E211", format!("sort supports [int], [float], [str], [bool], [enum], got {ty}")));
            }
            return Ok(ty);
        }
        if matches!(name, "array_contains" | "array_index") {
            if args.len() != 2 { return Err(arity("2")); }
            let ty = self.value(&args[0])?;
            let Array(item) = &ty else {
                return Err(Error::new(args[0].pos, "E211", format!("'{name}' expects an array, got {ty}")));
            };
            let item = (**item).clone();
            let got = self.value_expected(&args[1], Some(&item))?;
            self.expect(args[1].pos, name, &item, got.clone())?;
            return Ok(if name == "array_contains" { Bool } else { Int });
        }
        if name == "concat" {
            if args.len() != 2 { return Err(arity("2")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Array(_)) {
                return Err(Error::new(args[0].pos, "E211", format!("concat expects arrays, got {ty}")));
            }
            let got = self.value_expected(&args[1], Some(&ty))?;
            self.expect(args[1].pos, name, &ty, got.clone())?;
            return Ok(ty);
        }
        if matches!(name, "first_opt" | "last_opt" | "choice") {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            let Array(item) = &ty else {
                return Err(Error::new(args[0].pos, "E211", format!("'{name}' expects an array, got {ty}")));
            };
            let item = (**item).clone();
            return Ok(if name == "choice" { item } else { Optional(Box::new(item)) });
        }
        if name == "get_or" {
            if args.len() != 3 { return Err(arity("3")); }
            let ty = self.value(&args[0])?;
            let Array(item) = &ty else {
                return Err(Error::new(args[0].pos, "E211", format!("get_or expects an array, got {ty}")));
            };
            let item = (**item).clone();
            { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Int, got)?; }
            let got = self.value_expected(&args[2], Some(&item))?;
            self.expect(args[2].pos, name, &item, got.clone())?;
            return Ok(item);
        }
        if name == "map_merge" {
            if args.len() != 2 { return Err(arity("2")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Map(_)) {
                return Err(Error::new(args[0].pos, "E211", format!("map_merge expects maps, got {ty}")));
            }
            let got = self.value_expected(&args[1], Some(&ty))?;
            self.expect(args[1].pos, name, &ty, got.clone())?;
            return Ok(ty);
        }
        if name == "json_stringify" {
            if args.len() != 1 { return Err(arity("1")); }
            self.value(&args[0])?;
            return Ok(Str);
        }
        if matches!(name, "run_cmd" | "run_cmd_input") {
            let want = if name == "run_cmd" { 3 } else { 4 };
            if args.len() != want { return Err(arity(&want.to_string())); }
            let argv_ty = Array(Box::new(Str));
            { let got = self.value_expected(&args[0], Some(&argv_ty))?; self.expect(args[0].pos, name, &argv_ty, got)?; }
            let rest = if name == "run_cmd" { &args[1..] } else {
                { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Str, got)?; }
                &args[2..]
            };
            for arg in rest { let got = self.value(arg)?; self.expect(arg.pos, name, &Int, got)?; }
            return Ok(Tuple(vec![Int, Str, Str]));
        }
        // Fixed-signature builtins: (argument types, return type).
        let fixed: Option<(&[Type], Type)> = match name {
            "args" => Some((&[], Array(Box::new(Str)))),
            "arena_mark" | "arena_used" | "gc_collect" => Some((&[], Int)),
            "yield_now" => Some((&[], Void)),
            "gc_stats" => Some((&[], Array(Box::new(Int)))),
            "gc_set_threshold" => Some((&[Int], Void)),
            "https_request" => Some((&[Str, Str, Str, Str, Int, Int], Result(Box::new(Str), Box::new(Str)))),
            "ptr_null" => Some((&[], Ptr(Box::new(Void)))),
            "chr" => Some((&[Int], Str)),
            "ord" => Some((&[Str], Int)),
            "ptr_alloc" | "ptr_from_int" => Some((&[Int], Ptr(Box::new(Void)))),
            "ptr_free" => Some((&[Ptr(Box::new(Void))], Void)),
            "ptr_to_int" => Some((&[Ptr(Box::new(Void))], Int)),
            "ptr_is_null" => Some((&[Ptr(Box::new(Void))], Bool)),
            "ptr_read_int" | "ptr_read_byte" => Some((&[Ptr(Box::new(Void)), Int], Int)),
            "ptr_write_int" | "ptr_write_byte" => Some((&[Ptr(Box::new(Void)), Int, Int], Void)),
            "ptr_read_ptr" => Some((&[Ptr(Box::new(Void)), Int], Ptr(Box::new(Void)))),
            "ptr_write_ptr" => Some((&[Ptr(Box::new(Void)), Int, Ptr(Box::new(Void))], Void)),
            "ptr_read_float" => Some((&[Ptr(Box::new(Void)), Int], Float)),
            "ptr_write_float" => Some((&[Ptr(Box::new(Void)), Int, Float], Void)),
            "str_ptr" => Some((&[Str], Ptr(Box::new(Void)))),
            "ptr_str" => Some((&[Ptr(Box::new(Void))], Str)),
            "arena_reset" => Some((&[Int], Bool)),
            "input" => Some((&[], Str)),
            "term_raw" => Some((&[Bool], Bool)),
            "read_key" => Some((&[Int], Str)),
            "write_str" => Some((&[Str], Void)),
            "now" | "now_ms" => Some((&[], Int)),
            "x25519_secret" => Some((&[], Bytes)),
            "env" | "read_file" => Some((&[Str], Str)),
            "read_bytes" => Some((&[Str], Bytes)),
            "exists" | "delete_file" | "make_dir" => Some((&[Str], Bool)),
            "file_mode" => Some((&[Str], Int)),
            "chmod_file" => Some((&[Str, Int], Bool)),
            "rename_file" => Some((&[Str, Str], Bool)),
            "write_file_atomic" => Some((&[Str, Str, Int], Bool)),
            "write_bytes_atomic" => Some((&[Str, Bytes, Int], Bool)),
            "exit" | "sleep_ms" | "tcp_listen" | "tcp_accept" | "tcp_close" | "tcp_port" => {
                Some((&[Int], if name == "exit" || name == "sleep_ms" || name == "tcp_close" { Void } else { Int }))
            }
            "rand_bytes" => Some((&[Int], Bytes)),
            "hex" => Some((&[Bytes], Str)),
            "unhex" => Some((&[Str], Bytes)),
            "sha256" | "sha512" | "x25519_public" => Some((&[Bytes], Bytes)),
            "write_file" | "append_file" => Some((&[Str, Str], Bool)),
            "write_bytes" => Some((&[Str, Bytes], Bool)),
            "hmac_sha256" | "x25519_shared" => Some((&[Bytes, Bytes], Bytes)),
            "tcp_connect" => Some((&[Str, Int], Int)),
            "tcp_connect_timeout" => Some((&[Str, Int, Int], Int)),
            "tcp_send" | "tcp_send_nb" => Some((&[Int, Bytes], Int)),
            "tcp_recv" => Some((&[Int, Int], Bytes)),
            "tcp_poll" => Some((&[Int, Int], Int)),
            "tcp_recv_timeout" => Some((&[Int, Int, Int], Bytes)),
            "tcp_set_nonblocking" => Some((&[Int, Bool], Bool)),
            "tcp_reactor_new" => Some((&[], Int)),
            "tcp_reactor_add" | "tcp_reactor_mod" => {
                Some((&[Int, Int, Bool], Bool))
            }
            "tcp_reactor_del" => Some((&[Int, Int], Bool)),
            "tcp_reactor_wait" => {
                Some((&[Int, Int], Array(Box::new(Int))))
            }
            "tcp_reactor_close" => Some((&[Int], Void)),
            "tcp_recv_nb" => {
                Some((&[Int, Int], Array(Box::new(Bytes))))
            }
            "contains" | "starts_with" | "ends_with" => Some((&[Str, Str], Bool)),
            "trim" | "trim_start" | "trim_end" | "lower" | "upper" | "json_escape"
            | "url_encode" | "url_decode" | "path_basename" | "path_dirname" | "path_extname"
            | "env_get" => None,
            "replace" => Some((&[Str, Str, Str], Str)),
            "repeat" => Some((&[Str, Int], Str)),
            "pad_start" | "pad_end" => Some((&[Str, Int, Str], Str)),
            "path_join" => Some((&[Str, Str], Str)),
            "list_dir" => Some((&[Str], Array(Box::new(Str)))),
            "is_dir" | "is_file" | "env_has" | "json_valid" => Some((&[Str], Bool)),
            "file_size" | "parse_date" => Some((&[Str], Optional(Box::new(Int)))),
            "copy_file" => Some((&[Str, Str], Bool)),
            "cwd" | "home_dir" | "temp_dir" => Some((&[], Str)),
            "env_set" => Some((&[Str, Str], Bool)),
            "wall_ms" => Some((&[], Int)),
            "format_wib" | "format_utc7" => Some((&[Int], Str)),
            "date_parts" => Some((&[Int], Array(Box::new(Int)))),
            "json_keys" => Some((&[Str], Array(Box::new(Str)))),
            "json_len" => Some((&[Str], Int)),
            "json_get_str" => Some((&[Str, Str, Str], Str)),
            "json_get_int" => Some((&[Str, Str, Int], Int)),
            "json_get_float" => Some((&[Str, Str, Float], Float)),
            "json_get_bool" => Some((&[Str, Str, Bool], Bool)),
            "base64_encode" => Some((&[Bytes], Str)),
            "base64_decode" => Some((&[Str], Array(Box::new(Bytes)))),
            "crc32" => Some((&[Bytes], Int)),
            "sha1" | "md5" => Some((&[Bytes], Str)),
            "floor" | "ceil" | "round" | "trunc" | "sqrt" | "log" | "exp" | "sin" | "cos"
            | "tan" | "asin" | "acos" | "atan" => Some((&[Float], Float)),
            "pow" | "atan2" => Some((&[Float, Float], Float)),
            "pi" | "e" | "rand_float" => Some((&[], Float)),
            "rand_int" => Some((&[Int, Int], Int)),
            "map_clear" => None,
            "json_parse" => Some((&[Str], Array(Box::new(Record("Json".into()))))),
            "json_null" | "json_array" | "json_object" => Some((&[], Record("Json".into()))),
            "json_bool" => Some((&[Bool], Record("Json".into()))),
            "json_int" => Some((&[Int], Record("Json".into()))),
            "json_float" => Some((&[Float], Record("Json".into()))),
            "json_str" => Some((&[Str], Record("Json".into()))),
            "json_push" => Some((&[Record("Json".into()), Record("Json".into())], Bool)),
            "json_set" => Some((&[Record("Json".into()), Str, Record("Json".into())], Bool)),
            "json_kind" => Some((&[Record("Json".into())], Int)),
            "json_get" => Some((&[Record("Json".into()), Str], Array(Box::new(Record("Json".into()))))),
            "json_at" => Some((&[Record("Json".into()), Int], Array(Box::new(Record("Json".into()))))),
            "json_as_str_or" => Some((&[Record("Json".into()), Str], Str)),
            "json_as_int_or" => Some((&[Record("Json".into()), Int], Int)),
            "json_as_float_or" => Some((&[Record("Json".into()), Float], Float)),
            "json_as_bool_or" => Some((&[Record("Json".into()), Bool], Bool)),
            "log10" => Some((&[Float], Float)),
            "hypot" => Some((&[Float, Float], Float)),
            "is_nan" | "is_inf" | "is_finite" => Some((&[Float], Bool)),
            "gcd" => Some((&[Int, Int], Int)),
            "count_substr" => Some((&[Str, Str], Int)),
            "split_ws" => Some((&[Str], Array(Box::new(Str)))),
            "parse_int_try" => Some((&[Str], Array(Box::new(Int)))),
            "parse_float_try" => Some((&[Str], Array(Box::new(Float)))),
            "path_stem" | "path_clean" => Some((&[Str], Str)),
            "path_is_absolute" => Some((&[Str], Bool)),
            "path_is_within" => Some((&[Str, Str], Bool)),
            "test_new" => Some((&[], Record("TestCtx".into()))),
            "test_check" => Some((&[Record("TestCtx".into()), Bool, Str], Void)),
            "test_done" => Some((&[Record("TestCtx".into())], Int)),
            "duration_str" => Some((&[Int], Str)),
            "iso8601" => Some((&[Int, Int], Array(Box::new(Str)))),
            "index_of" => Some((&[Str, Str], Int)),
            "substr" => Some((&[Str, Int, Int], Str)),
            "hkdf_sha256" => Some((&[Bytes, Bytes, Bytes, Int], Bytes)),
            "aes_gcm_encrypt" | "aes_gcm_decrypt" => {
                Some((&[Bytes, Bytes, Bytes, Bytes], Bytes))
            }
            "aes_cbc_encrypt" | "aes_cbc_decrypt" => Some((&[Bytes, Bytes, Bytes], Bytes)),
            "aes_gcm_decrypt_try" => {
                Some((&[Bytes, Bytes, Bytes, Bytes], Array(Box::new(Bytes))))
            }
            "aes_cbc_decrypt_try" => Some((&[Bytes, Bytes, Bytes], Array(Box::new(Bytes)))),
            _ => None,
        };
        if let Some((want, ret)) = fixed {
            if args.len() != want.len() {
                return Err(arity(&want.len().to_string()));
            }
            for (arg, ty) in args.iter().zip(want) {
                { let got = self.value(arg)?; self.expect(arg.pos, name, ty, got)?; }
            }
            return Ok(ret);
        }
        if matches!(name, "trim" | "trim_start" | "trim_end" | "lower" | "upper" | "json_escape"
            | "url_encode" | "url_decode" | "path_basename" | "path_dirname" | "path_extname") {
            if args.len() != 1 { return Err(arity("1")); }
            { let got = self.value(&args[0])?; self.expect(args[0].pos, name, &Str, got)?; }
            return Ok(Str);
        }
        if name == "env_get" {
            if args.len() != 2 { return Err(arity("2")); }
            for arg in args { let got = self.value(arg)?; self.expect(arg.pos, name, &Str, got)?; }
            return Ok(Str);
        }
        if name == "map_clear" {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Map(_)) {
                return Err(Error::new(args[0].pos, "E211", format!("map_clear expects a map, got {ty}")));
            }
            return Ok(Bool);
        }
        if matches!(name, "abs" | "sign") {
            if args.len() != 1 { return Err(arity("1")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Int | Float) {
                return Err(Error::new(args[0].pos, "E211", format!("'{name}' expects int or float, got {ty}")));
            }
            return Ok(ty);
        }
        if name == "clamp" {
            if args.len() != 3 { return Err(arity("3")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Int | Float) {
                return Err(Error::new(args[0].pos, "E211", format!("clamp expects int or float, got {ty}")));
            }
            for arg in &args[1..] { let got = self.value(arg)?; self.expect(arg.pos, name, &ty, got)?; }
            return Ok(ty);
        }
        if name == "epoch_from_parts" {
            if args.len() != 7 { return Err(arity("7")); }
            for arg in args { let got = self.value(arg)?; self.expect(arg.pos, name, &Int, got)?; }
            return Ok(Array(Box::new(Int)));
        }
        if name == "input" && args.len() == 1 {
            { let got = self.value(&args[0])?; self.expect(args[0].pos, name, &Str, got)?; }
            return Ok(Str);
        }
        let accepts_pair = matches!(name, "range" | "min" | "max");
        if accepts_pair && args.len() == 2 {
            if name == "range" {
                for arg in args {
                    { let got = self.value(arg)?; self.expect(arg.pos, name, &Int, got)?; }
                }
                return Ok(Array(Box::new(Int)));
            }
            let first = self.value(&args[0])?;
            if !matches!(first, Int | Float) {
                return Err(Error::new(
                    args[0].pos,
                    "E211",
                    format!("'{name}' expects int or float, got {first}"),
                ));
            }
            { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &first, got)?; }
            return Ok(first);
        }
        if matches!(name, "map_has" | "map_keys" | "map_values" | "map_del" | "map_get") {
            let want = if name == "map_get" { 3 } else if name == "map_keys" || name == "map_values" { 1 } else { 2 };
            if args.len() != want {
                return Err(arity(&want.to_string()));
            }
            let base = self.value(&args[0])?;
            let Map(value_ty) = &base else {
                return Err(Error::new(
                    args[0].pos,
                    "E211",
                    format!("'{name}' expects a map, got {base}"),
                ));
            };
            let value_ty = (**value_ty).clone();
            if name == "map_keys" {
                return Ok(Array(Box::new(Str)));
            }
            if name == "map_values" {
                return Ok(Array(Box::new(value_ty)));
            }
            { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Str, got)?; }
            if name == "map_get" {
                let got = self.value_expected(&args[2], Some(&value_ty))?;
                self.expect(args[2].pos, "map_get default", &value_ty, got.clone())?;
                return Ok(value_ty);
            }
            return Ok(Bool);
        }
        if name == "append" {
            if args.len() != 2 {
                return Err(arity("2"));
            }
            // append([], x) infers [typeof x].
            if empty_literal(&args[0]) {
                let item = self.value(&args[1])?;
                let want = Array(Box::new(item));
                let got = self.value_expected(&args[0], Some(&want))?;
                self.expect(args[0].pos, name, &want, got.clone())?;
                return Ok(want);
            }
            let base = self.value(&args[0])?;
            match &base {
                Bytes => {
                    { let got = self.value(&args[1])?; self.expect(args[1].pos, name, &Int, got)?; }
                    return Ok(Bytes);
                }
                Array(item) => {
                    let item = (**item).clone();
                    let got = self.value_expected(&args[1], Some(&item))?;
                    self.expect(args[1].pos, name, &item, got.clone())?;
                    return Ok(base);
                }
                _ => {
                    return Err(Error::new(
                        args[0].pos,
                        "E211",
                        format!("'append' expects an array or bytes, got {base}"),
                    ))
                }
            }
        }
        if name == "slice" {
            if args.len() != 3 {
                return Err(arity("3"));
            }
            let base = self.value(&args[0])?;
            if !matches!(base, Bytes | Array(_)) {
                return Err(Error::new(
                    args[0].pos,
                    "E211",
                    format!("'slice' expects bytes or an array, got {base}"),
                ));
            }
            for arg in &args[1..] {
                { let got = self.value(arg)?; self.expect(arg.pos, name, &Int, got)?; }
            }
            return Ok(base);
        }
        if args.len() != 1 {
            return Err(arity(if accepts_pair { "1 or 2" } else { "1" }));
        }
        let arg = self.value(&args[0])?;
        let invalid = |want: &str| {
            Error::new(
                args[0].pos,
                "E211",
                format!("'{name}' expects {want}, got {arg}"),
            )
        };
        match name {
            "print" => Ok(Void),
            "len" if matches!(arg, Str | Bytes | Array(_) | Map(_) | Optional(_) | Tuple(_)) => Ok(Int),
            "len" => Err(invalid("an array, map, str, bytes, optional or tuple")),
            "bool" if matches!(arg, Str | Int | Float) => Ok(Bool),
            "bool" => Err(invalid("str, int or float")),
            "sum" | "min" | "max" | "cumsum" => {
                let Array(item) = &arg else {
                    return Err(invalid("[int] or [float]"));
                };
                if !matches!(**item, Int | Float) {
                    return Err(invalid("[int] or [float]"));
                }
                let item = (**item).clone();
                Ok(if name == "cumsum" { arg } else { item })
            }
            "str" => Ok(Str),
            "int" if matches!(arg, Str | Float | Bool | Enum(_)) => Ok(Int),
            "int" => Err(invalid("str, float, bool or enum")),
            "float" if matches!(arg, Int | Str | Bool) => Ok(Float),
            "float" => Err(invalid("int, str or bool")),
            "bytes" if arg == Str => Ok(Bytes),
            "bytes" => Err(invalid("str")),
            "range" => {
                self.expect(args[0].pos, "range", &Int, arg.clone())?;
                Ok(Array(Box::new(Int)))
            }
            _ => unreachable!(),
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(source: &str) -> Result<Types, Error> {
        let module = parse_module(source).unwrap_or_else(|err| panic!("{source}: {err:?}"));
        check(&module.functions, &module.records, &module.enums, &module.consts, &module.externs)
    }

    fn rejects(source: &str, code: &str) {
        let err = checked(source).expect_err(source);
        assert_eq!(err.code, code, "{source}: {err:?}");
        assert!(source.is_char_boundary(err.pos), "{source}: {err:?}");
    }

    fn checked_strict(source: &str) -> Result<Types, Error> {
        let module = parse_module(source).unwrap_or_else(|err| panic!("{source}: {err:?}"));
        check_with_options(
            &module.functions,
            &module.records,
            &module.enums,
            &module.consts,
            &module.externs,
            &CheckOptions {
                strict_effects: true,
                exempt_fns: Default::default(),
            },
        )
    }

    fn rejects_strict(source: &str, code: &str) {
        let err = checked_strict(source).expect_err(source);
        assert_eq!(err.code, code, "{source}: {err:?}");
    }

    #[test]
    fn expanding_generics_do_not_converge() {
        // A recursive generic call with growing types, and a
        // record field naming a growing instantiation of its
        // own record: both refuse with E216 instead of
        // expanding until memory runs out.
        rejects(
            "fn wrap[T](x: T) -> void { wrap([x]) } wrap(1)",
            "E216",
        );
        rejects(
            "record Box[T] { v: Box[[T]] } fn f(b: Box[int]) -> int = 1 print(1)",
            "E216",
        );
        // Tuple expansion is bounded even earlier: the
        // tuple-in-tuple ban (E203) refuses the second
        // level, before the byte bound would. The byte
        // bound stays as defence in depth for type text
        // that grows without nesting (record fields).
        rejects(
            "fn f[T](x: T) -> void { f((x, x)) } f(1)",
            "E203",
        );
        rejects(
            "fn f[T](x: T) -> void { f({\"a\": x}) } f(1)",
            "E216",
        );
        // Deep but finite nesting still checks.
        checked(
            "fn wrap[T](x: T) -> [T] = [x] print(wrap(wrap(wrap(wrap(1)))))",
        )
        .unwrap();
    }

    #[test]
    fn long_flat_chains_check_and_report_deep_errors() {
        // Flat chains have no length limit: binary, concat,
        // pipe, and ?? chains far past the old height bound
        // check, and a type error deep in a chain still
        // reports at its own position.
        let binary = format!("fn main() {{ print(1{}) }}", " + 1".repeat(4999));
        checked(&binary).unwrap();
        let concat = format!("fn main() {{ print(\"x\"{}) }}", " + \"x\"".repeat(4999));
        checked(&concat).unwrap();
        let pipe = format!(
            "fn inc(n: int) -> int = n + 1 fn main() {{ print(0{}) }}",
            " |> inc".repeat(4999)
        );
        checked(&pipe).unwrap();
        let coalesce = format!(
            "fn main() {{ let x: int? = none print(x{} ?? 7) }}",
            " ?? x".repeat(4999)
        );
        checked(&coalesce).unwrap();
        let bad = format!("fn main() {{ print(1{} + \"x\") }}", " + 1".repeat(4999));
        let err = checked(&bad).expect_err("bad chain");
        assert_eq!(err.pos, bad.rfind(" + \"x\"").unwrap() + 1, "{err:?}");
    }

    #[test]
    fn strict_effects_exact_declarations() {
        // Exact declarations pass, including main and pure.
        checked_strict(
            "fn load(p: str) needs fs -> str { return read_file(p) } \
             fn double(n: int) needs pure -> int { return n * 2 } \
             fn main() needs io, fs { print(double(21), len(load(\"x\"))) }",
        )
        .unwrap();
        // provide satisfies without a declaration.
        checked_strict(
            "fn load(p: str) needs fs -> str { return read_file(p) } \
             fn main() needs io { provide fs { print(len(load(\"x\"))) } }",
        )
        .unwrap();
        // time/subprocess spellings normalize to clock/process.
        checked_strict(
            "fn stamp() needs time -> int { return now_ms() } \
             fn main() needs io, clock { print(stamp()) }",
        )
        .unwrap();
        // Missing, unused, unknown, duplicate, pure-mixed.
        rejects_strict(
            "fn load(p: str) -> str { return read_file(p) } \
             fn main() needs io { print(load(\"x\")) }",
            "E230",
        );
        rejects_strict(
            "fn f() needs fs, io -> int { print(1) return 1 } \
             fn main() needs io, fs { print(f()) }",
            "E233",
        );
        rejects_strict(
            "fn f() needs bogus -> int { return 1 } \
             fn main() needs io { print(f()) }",
            "E233",
        );
        rejects_strict(
            "fn f() needs fs, fs -> int { return len(read_file(\"x\")) } \
             fn main() needs io, fs { print(f()) }",
            "E233",
        );
        rejects_strict(
            "fn f() needs pure, fs -> int { return len(read_file(\"x\")) } \
             fn main() needs io, fs { print(f()) }",
            "E233",
        );
        // Transitive: the intermediate is judged, and a caller
        // that declares the effect is not blamed for it.
        rejects_strict(
            "fn inner() -> str { return read_file(\"x\") } \
             fn outer() needs fs -> str { return inner() } \
             fn main() needs io, fs { print(outer()) }",
            "E230",
        );
        // Strict-only builtin spellings are caught.
        rejects_strict(
            "fn roll() -> int { return rand_int(1, 6) } \
             fn main() needs io { print(roll()) }",
            "E230",
        );
        rejects_strict(
            "fn f() -> bool { return env_set(\"X\", \"1\") } \
             fn main() needs io { print(f()) }",
            "E230",
        );
        // A lambda charges the referencing function.
        checked_strict(
            "fn main() needs io { let g = fn() -> int { print(1) return 2 } print(g()) }",
        )
        .unwrap();
        rejects_strict(
            "fn main() { let g = fn() -> int { print(1) return 2 } print(g()) }",
            "E230",
        );
        // Extern calls are process in strict mode.
        checked_strict(
            "extern fn getpid() -> int \
             fn main() needs io, process { print(getpid()) }",
        )
        .unwrap();
        rejects_strict(
            "extern fn getpid() -> int \
             fn main() needs io { print(getpid()) }",
            "E230",
        );
        // Default mode is unchanged: no declaration, no check;
        // an unused declaration is fine.
        checked(
            "fn load(p: str) -> str { return read_file(p) } \
             fn f() needs fs -> int { return 1 } \
             fn main() { print(load(\"x\"), f()) }",
        )
        .unwrap();
    }

    #[test]
    fn alias_aware_ownership() {
        // Move through one alias moves the group, both ways,
        // and transitively.
        rejects(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let a = [1] let b = a print(consume(move a)) print(sum(b))",
            "E231",
        );
        rejects(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let a = [1] let b = a let c = b \
             print(consume(move c)) print(sum(a))",
            "E231",
        );
        // Assignment alias, and borrow/move conflict via alias.
        rejects(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let a = [1] let b = [2] b = a \
             print(consume(move a)) print(sum(b))",
            "E231",
        );
        rejects(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let a = [1] let b = a \
             print(sum(borrow b) + consume(move a))",
            "E232",
        );
        // Revival and reassignment break the alias; the other
        // member keeps the old value.
        checked(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let a = [1] let b = a print(consume(move a)) \
             a = [3] print(sum(a)) b = [4] print(sum(b))",
        )
        .unwrap();
        checked(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let a = [1] let b = a b = [9] \
             print(consume(move a)) print(sum(b))",
        )
        .unwrap();
        // Copy types never alias.
        checked("let a = 1 let b = a print(move a) print(b)").unwrap();
        // Alias formed in one branch still counts after it.
        rejects(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let a = [1] let b = [2] let c = true \
             if c { b = a } print(consume(move a)) print(sum(b))",
            "E231",
        );
        // Field/index reads alias the root local, both ways.
        rejects(
            "record Box { items: [int] } \
             fn consume(xs: [int]) -> int { return sum(xs) } \
             fn take(b: Box) -> int { return sum(b.items) } \
             let box = Box{items: [1]} let b = box.items \
             print(take(move box)) print(sum(b))",
            "E231",
        );
        rejects(
            "fn consume(xs: [int]) -> int { return sum(xs) } \
             let rows = [[1, 2]] let b = rows[0] \
             print(consume(move b)) print(sum(rows[0]))",
            "E231",
        );
        // Storing a local into a field aliases the roots.
        rejects(
            "record Box { items: [int] } \
             fn consume(xs: [int]) -> int { return sum(xs) } \
             let box = Box{items: []} let a = [1] box.items = a \
             print(consume(move a)) print(sum(box.items))",
            "E231",
        );
        // A copy field never aliases, and reassigning the
        // field-read binding breaks the alias.
        checked(
            "record Box { items: [int], n: int } \
             fn consume(xs: [int]) -> int { return sum(xs) } \
             fn take(b: Box) -> int { return sum(b.items) } \
             let box = Box{items: [1], n: 2} let n = box.n \
             let b = box.items b = [9] \
             print(take(move box)) print(sum(b) + n)",
        )
        .unwrap();
    }

    #[test]
    fn forward_calls_and_expression_types() {
        use Type::*;
        let src = "fn main() = print(first())
                   fn first() = flags(2)[0] && !false
                   fn flags(n: int) = [n > 1, true]";
        let types = checked(src).unwrap();
        assert_eq!(types.ret["main"], Void);
        assert_eq!(types.ret["first"], Bool);
        assert_eq!(types.ret["flags"], Array(Box::new(Bool)));
        let nodes = [
            ("print", Void),
            ("first()", Bool),
            ("flags(2)", Array(Box::new(Bool))),
            ("2", Int),
            ("[0]", Bool),
            ("0", Int),
            ("&&", Bool),
            ("!", Bool),
            ("false", Bool),
            ("[n", Array(Box::new(Bool))),
            ("n >", Int),
            (">", Bool),
            ("1", Int),
            ("true", Bool),
        ];
        assert_eq!(types.expr.len(), nodes.len());
        for (text, ty) in nodes {
            let pos = src.find(text).unwrap();
            let got = types.expr.iter().find(|((_, p), _)| *p == pos).map(|(_, t)| t);
            assert_eq!(got, Some(&ty), "{text}");
        }
    }

    #[test]
    fn consts_type_check_and_reject_bad_uses() {
        let types = checked(
            "const limit = 10 const server: str = \"s.whatsapp.net\" const on = true \
             const alias = limit const neg = -5 \
             fn main() { print(limit + alias + neg); print(server); print(on) }",
        )
        .unwrap();
        assert_eq!(types.consts["limit"], ConstValue::Int(10));
        assert_eq!(types.consts["alias"], ConstValue::Int(10));
        assert_eq!(types.consts["neg"], ConstValue::Int(-5));
        for (src, code) in [
            ("const x = 1 fn main() { x = 2 }", "E219"),
            ("const x = 1 fn main() { x += 2 }", "E219"),
            ("const x = 1 const x = 2 fn main() {}", "E219"),
            ("const x: str = 1 fn main() {}", "E219"),
            ("const x = [1] fn main() {}", "E219"),
            ("const x = len(\"a\") fn main() {}", "E219"),
            ("const x = y const y = x fn main() {}", "E219"),
            ("const x = missing fn main() {}", "E219"),
            ("const print = 1 fn main() {}", "E219"),
            ("const x = 1 fn x() = 2 fn main() {}", "E202"),
            ("const x = 1 fn main() { let x = 2 }", "E204"),
            ("const x = 1 print(x + true)", "E213"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn every_member_of_a_cycle_needs_an_annotation() {
        let src = "fn odd(n: int) -> bool = n > 0 && even(n - 1)
                   fn even(n: int) -> bool = n == 0 || odd(n - 1)
                   print(odd(5))";
        checked(src).unwrap();
        rejects(&src.replacen("-> bool", "", 1), "E208");
        rejects(&src.replace("-> bool", ""), "E208");
        rejects("fn f() { if true { print(f()) } } fn main() {}", "E208");
        checked("fn f() -> void { f() } fn main() {}").unwrap();
    }

    #[test]
    fn signatures_and_collisions() {
        for (src, code) in [
            ("fn helper() {}", "E200"),
            ("fn main(n: int) {}", "E201"),
            ("fn main() -> int = 1", "E201"),
            ("fn main() = 1", "E211"),
            ("fn main() {} fn main() {}", "E202"),
            ("fn sum() {} fn main() {}", "E202"),
            ("fn f(a: void) {} fn main() {}", "E203"),
            ("fn f(a: [void]) {} fn main() {}", "E203"),
            ("fn f() -> [void] {} fn main() {}", "E203"),
            ("fn f(x, x: int) {} fn main() {}", "E204"),
            ("let print = 1", "E204"),
            ("let data = 1; fn data() = 1", "E204"),
            ("fn f(x: bool) = x; f(1)", "E211"),
            ("fn f(x: bool) = x; f()", "E207"),
            ("missing()", "E206"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn lexical_scopes_and_control_flow() {
        checked(
            "let a = 1; if true { let b = a } else { let b = false }
                 for b in [1, 2] { a = a + b } let b = true; while b { b = false }",
        )
        .unwrap();
        for (src, code) in [
            ("let a = 1; if true { let a = 2 }", "E204"),
            ("let a = 1; for a in [2] {}", "E204"),
            ("for a in [2] { let a = 5 }", "E204"),
            ("fn f(a: bool) { let a = 1 } fn main() {}", "E204"),
            ("if true { let a = 1 } print(a)", "E205"),
            ("for n in [1] {} n = 1", "E205"),
            ("let a = a", "E205"),
            ("let a = 1; a = false", "E211"),
            ("if 1 {}", "E211"),
            ("while 1 {}", "E211"),
            ("for c in \"abc\" {}", "E215"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn discard_underscore_binds_nothing_and_repeats() {
        // `_` may repeat in every binding position and binds
        // nothing, so reading or assigning it is unknown (E205),
        // while ordinary duplicate names still fail with E204.
        checked(
            "fn f(_, _: int, _: str) -> int { return 7 } \
             fn main() { let _ = 1; let _ = \"x\"; \
               for _ in [1] { let _ = 2 } \
               for _, _ in [3] {} \
               for _ in range(2) { for _ in range(2) {} } \
               let (_, _) = (1, \"y\"); \
               let xs = [1 for _ in [1, 2]]; \
               try { throw 1 } catch (_: int) {} \
               let _ = f(1, 2, \"z\"); print(xs) }",
        )
        .unwrap();
        for src in [
            "fn main() { let _ = 1; print(_) }",
            "fn f(_: int) -> int { return _ } fn main() { print(f(1)) }",
            "fn main() { _ = 1 }",
            "fn main() { let _ = 1; _ += 1 }",
            "fn main() { let _ = 1; let g = fn() -> int { return _ }; print(g()) }",
        ] {
            rejects(src, "E205");
        }
        rejects("fn main() { let x = 1; let x = 2 }", "E204");
        rejects("fn f(x, x: int) {} fn main() {}", "E204");
    }

    #[test]
    fn returns_and_fallthrough() {
        let src = "fn choose(x: bool) { if x { return 1 } else { return 0 } } print(choose(true))";
        assert_eq!(checked(src).unwrap().ret["choose"], Type::Int);
        for (body, code) in [
            ("-> int {}", "E209"),
            ("{ if x { return 1 } }", "E209"),
            ("{ while x { return 1 } }", "E209"),
            ("{ for n in range(0) { return n } }", "E209"),
            ("{ if x { return } return 1 }", "E211"),
            ("{ if x { return x } return 1 }", "E211"),
            ("-> int { return }", "E211"),
            ("-> bool { return 0 }", "E211"),
            ("{ if x { return } else { return } print(x) }", "E210"),
        ] {
            rejects(&format!("fn f(x: bool) {body} fn main() {{}}"), code);
        }
    }

    #[test]
    fn arrays_and_builtins() {
        checked(
            r#"let names = ["a", "b"]; print(names); print(len(names));
                    print(len(names[0])); print(sum(range(-1, 3)));
                    print(str(false) + str(42) + str("!")); print(range(4))"#,
        )
        .unwrap();
        for (src, code) in [
            ("let a = []", "E214"),
            ("let a: [void] = []", "E203"),
            ("let a = [1, false]", "E211"),
            ("print([1][true])", "E211"),
            ("let a = {}", "E218"),
            ("let a = print(1)", "E212"),
            ("print(print(1))", "E212"),
            ("len()", "E207"),
            ("len(1)", "E211"),
            ("sum([false])", "E211"),
            ("range()", "E207"),
            ("range(1, 2, 3)", "E207"),
            ("range(0, true)", "E211"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn ternary_branches_and_reduction_calls_infer_forward() {
        let src = r#"
            fn pick() = ready() ? left() : right()
            fn total() = sum(size(word) for word in words() if keep(word))
            fn ready() = true
            fn left() = ["a"]
            fn right() = ["b"]
            fn words() = pick()
            fn keep(s: str) = s != ""
            fn size(s: str) = len(s)
            print(total())"#;
        let types = checked(src).unwrap();
        assert_eq!(types.ret["pick"], Type::Array(Box::new(Type::Str)));
        assert_eq!(types.ret["total"], Type::Int);
        assert_eq!(types.expr[&("total".to_string(), src.find("sum(").unwrap())], Type::Int);
        assert_eq!(types.expr[&("total".to_string(), src.find("keep(").unwrap())], Type::Bool);
        assert_eq!(types.expr[&("total".to_string(), src.find("word)").unwrap())], Type::Str);
        for (src, code) in [
            ("1 ? 2 : 3", "E211"),
            ("true ? 2 : false", "E211"),
            ("false ? [1] : [true]", "E211"),
            ("true ? print(1) : print(2)", "E212"),
            ("true ? 1 : print(2)", "E212"),
            ("fn f() = true ? 1 : f(); print(f())", "E208"),
            ("fn f() = sum(f() for x in [1]); print(f())", "E208"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn reductions_scope_the_iteration_variable() {
        checked(
            r#"sum(x * 2 for x in range(5) if x > 0) + max(len(x) for x in ["ab"]);
               min(sum(i for i in range(n) if i < n) for n in [1, 2]);
               sum((flag ? 1 : 0) for flag in [true, false] if flag);
               let x = false"#,
        )
        .unwrap();
        for (src, code) in [
            ("sum(x for x in [x])", "E205"),
            ("sum(x for x in [1]) + x", "E205"),
            ("let x = 2; max(x for x in [1])", "E204"),
            ("sum(min(x for x in [1]) for x in [1])", "E204"),
            ("sum(x for x in 123)", "E215"),
            ("sum(x for x in [false])", "E211"),
            ("max(x for x in [1] if x)", "E211"),
            ("min(print(x) for x in [1])", "E212"),
            ("min(x for x in [1] if print(x))", "E212"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn extrema_overloads_and_cumulative_sum() {
        let types = checked(
            "fn running() = cumsum(range(3))
             fn span() = max(running()) - min([1, 2])
             print(max(0, min(span(), running()[1])))",
        )
        .unwrap();
        assert_eq!(types.ret["running"], Type::Array(Box::new(Type::Int)));
        assert_eq!(types.ret["span"], Type::Int);
        for (src, code) in [
            ("min()", "E207"),
            ("max(1, 2, 3)", "E207"),
            ("min(1)", "E211"),
            ("max([true])", "E211"),
            ("max([1], 1)", "E211"),
            ("min(1, false)", "E211"),
            ("cumsum([1], [2])", "E207"),
            ("cumsum([false])", "E211"),
            ("cumsum(5)", "E211"),
            ("fn cumsum() {} fn main() {}", "E202"),
            ("let min = 1", "E204"),
            ("let max = 1", "E204"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn operators_and_utf8_offsets() {
        checked(
            r#"print(-1 * 2 / 3 % 4 - 5 + 6);
                    print(1 <= 2 && 3 < 4 || !false && 5 >= 6);
                    print("a" != "b"); print(true == false); print([1] == [1])"#,
        )
        .unwrap();
        for src in [
            "true + 1",
            "!2",
            "-false",
            "1 && 2",
            "1 == true",
            "\"a\" < \"b\"",
        ] {
            rejects(src, "E213");
        }
        let src = "print(\"é\" + 1)";
        let err = checked(src).unwrap_err();
        assert_eq!(err.code, "E213");
        assert_eq!(err.pos, src.find('+').unwrap());
    }
    #[test]
    fn extern_signatures_are_a_closed_subset() {
        let types = checked(
            "extern \"m\" fn cbrt(x: float) -> float\n\
             extern fn strcmp(a, b: str) -> int\n\
             record Div { quot: int, rem: int }\n\
             extern fn ldiv(numer: int, denom: int) -> Div\n\
             extern fn qsort(base: ptr, count: int, size: int, \
             cmp: fn(ptr, ptr) -> int)\n\
             print(cbrt(27.0) + float(strcmp(\"a\", \"b\")))",
        )
        .unwrap();
        assert_eq!(types.externs.len(), 4);
        for (source, code) in [
            ("extern fn f(xs: [int]) -> int\nprint(1)", "E220"),
            ("extern fn f(x: bytes) -> int\nprint(1)", "E220"),
            ("extern fn f() -> [int]\nprint(1)", "E220"),
            ("extern fn print(x: int) -> int\nprint(1)", "E220"),
            ("extern fn gc_evil(x: int) -> int\nprint(1)", "E220"),
            ("extern \"../evil\" fn f() -> int\nprint(1)", "E220"),
            ("extern fn f(x, x: int) -> int\nprint(1)", "E220"),
            ("extern fn f(x: int) -> int\nfn f(x: int) = x\nprint(f(1))", "E202"),
            ("extern fn f(x: int) -> int\nprint(f(\"a\"))", "E211"),
            ("extern fn f(x: int) -> int\nprint(f())", "E207"),
            (
                "record Node { next: Node, value: int }\n\
                 extern fn f(n: Node) -> int\nprint(1)",
                "E220",
            ),
            (
                "record Holder { cmp: fn(ptr, ptr) -> int, n: int }\n\
                 extern fn f(h: Holder) -> int\nprint(1)",
                "E220",
            ),
            (
                "extern fn f(cmp: fn(fn(int) -> int) -> int)\nprint(1)",
                "E220",
            ),
            (
                "extern fn f(sig: int, handler: fn(int) -> void) \
                 -> fn(int) -> void\nprint(1)",
                "E220",
            ),
        ] {
            rejects(source, code);
        }
    }

    #[test]
    fn long_const_chains_do_not_overflow_the_stack() {
        let mut source = String::from("const c0 = 1\n");
        for i in 1..5000 {
            source.push_str(&format!("const c{i} = c{}\n", i - 1));
        }
        source.push_str("print(c4999)");
        assert!(checked(&source).is_ok());
        rejects("const a = b\nconst b = a\nprint(a)", "E219");
    }

    #[test]
    fn floats_and_new_builtins_type_check() {
        checked(
            "let x: float = 1.5\nlet ys = [x, float(2), float(\"2.5\")]\n\
             print(sum(ys) + max(x, 2.5) + min(ys) + cumsum(ys)[2])\n\
             print(sum(v * 2.0 for v in ys if v > 1.0))\n\
             print(int(x) + int(\"-3\"))\n\
             print(x < 2.0 && x == 1.5)\n\
             let r = aes_gcm_decrypt_try(bytes(\"\"), bytes(\"\"), bytes(\"\"), bytes(\"\"))\n\
             print(len(r))\n\
             print(chmod_file(\"f\", 0o600) && rename_file(\"a\", \"b\") && delete_file(\"b\"))\n\
             print(write_bytes_atomic(\"f\", bytes(\"x\"), 0o600))\n\
             print(write_file_atomic(\"f\", \"x\", 0o644))\n\
             print(file_mode(\"f\") + now_ms())\n\
             print(make_dir(\"d\"))\n\
             print(tcp_poll(0, 0) + tcp_connect_timeout(\"127.0.0.1\", 80, 100))\n\
             print(fd_poll([0], 0))\nprint(fd_poll_write([1], 0))\n\
             print(len(tcp_recv_timeout(0, 1, 0)) + tcp_send_nb(1, bytes(\"\")))\n\
             print(tcp_set_nonblocking(0, true))\n\
             print(len(zlib_compress(bytes(\"x\"))) + len(zlib_compress(bytes(\"x\"), 9)))\n\
             print(len(zlib_decompress(bytes(\"\"))) + len(gzip_decompress(bytes(\"\"), 100)))\n\
             print(len(gzip_compress(bytes(\"\"))))\n\
             let mark = arena_mark()\n\
             print(arena_reset(mark) && arena_used() >= 0)",
        )
        .unwrap();
        for (src, code) in [
            ("print(1.5 + 1)", "E213"),
            ("print(1.5 & 1.5)", "E213"),
            ("print(1.5 < 2)", "E213"),
            ("print(~1.5)", "E213"),
            ("let x: float = 1", "E211"),
            ("print(sum([true]))", "E211"),
            ("print(min(1.5, 2))", "E211"),
            ("record float { x: int } print(1)", "E216"),
            ("let float = 1.5", "E204"),
            ("print(zlib_compress(\"x\"))", "E211"),
            ("print(zlib_decompress(bytes(\"\"), \"x\"))", "E211"),
            ("print(gzip_compress(bytes(\"\"), 1, 2))", "E207"),
            ("print(arena_reset(\"x\"))", "E211"),
            ("print(arena_mark(1))", "E207"),
        ] {
            rejects(src, code);
        }
    }

    #[test]
    fn records_and_maps_type_check() {
        use Type::*;
        let types = checked(
            r#"record Jid { user: str, device: int }
             record Node { tag: str, attrs: {str: str}, kids: [Node], data: bytes }
             fn label(j: Jid) = j.user
             fn make() -> Node = Node{tag: "iq", attrs: {}, kids: [], data: bytes("")}
             let j = Jid{device: 0, user: "628"}
             j.device += 1
             let m: {str: int} = {}
             m["a"] = 1
             m["a"] += 2
             let n = make()
             n.attrs["id"] = "7"
             n.kids = append(n.kids, make())
             print(label(j) + str(m["a"]) + n.kids[0].tag)
             print(map_has(m, "a") && map_get(m, "b", 9) == 9 && len(map_keys(m)) == 1)
             print(j == Jid{user: "628", device: 1})
             print(str(n))
             for k in m { print(k) }
             print(map_del(m, "a"))"#,
        )
        .unwrap();
        assert_eq!(types.ret["make"], Record("Node".into()));
        // Empty literals infer from context.
        checked(r#"let xs: [[int]] = [[], [1]]; let m = {"a": {}, "b": {"x": 1}}; print(xs[1][0] + m["b"]["x"])"#).unwrap();
        checked("fn f(m: {str: int}) = len(m); print(f({}))").unwrap();
        checked(r#"let m = true ? {} : {"a": 1}; print(m["a"])"#).unwrap();
    }

    #[test]
    fn records_and_maps_reject_bad_programs() {
        for (src, code) in [
            ("record Jid { user: str } let j = Jid{}", "E217"),
            ("record Jid { user: str } let j = Jid{user: 1}", "E211"),
            (r#"record Jid { user: str, device: int } let j = Jid{user: "a"}"#, "E217"),
            (r#"record Jid { user: str } let j = Jid{user: "a", user: "b"}"#, "E217"),
            (r#"record Jid { user: str } let j = Jid{user: "a", extra: 1}"#, "E217"),
            (r#"record Jid { user: str } let j = Jid{user: "a"} print(j.device)"#, "E217"),
            (r#"let j = Jid{user: "a"}"#, "E216"),
            ("fn f(x: Jid) = 1 print(1)", "E216"),
            ("record Jid { user: str } record Jid { user: str } print(1)", "E216"),
            ("record Jid { user: str, user: int } print(1)", "E217"),
            ("record Jid { user: void } print(1)", "E203"),
            ("record print { user: str } print(1)", "E216"),
            ("record Jid { user: str } fn Jid() = 1 print(1)", "E202"),
            ("record Jid { user: str } let Jid = 1", "E204"),
            ("print(1 .user)", "E217"),
            ("let m = {1: 2}", "E211"),
            (r#"let m = {"a": 1, "b": true}"#, "E211"),
            (r#"let m: {str: int} = {"a": true}"#, "E211"),
            (r#"let m = {"a": 1} print(m[0])"#, "E211"),
            (r#"let m = {"a": 1} m["a"] = true"#, "E211"),
            (r#"let m = {"a": 1} m["a"] += true"#, "E213"),
            ("let xs = [1] xs[0] = 2", "E218"),
            (r#"let b = bytes("a") b[0] = 2"#, "E218"),
            ("let m = {}", "E218"),
            (r#"print(map_has([1], "a"))"#, "E211"),
            (r#"print(map_get({"a": 1}, "a", true))"#, "E211"),
            (r#"print(map_keys({"a": 1}, "a"))"#, "E207"),
            ("let m: {str: int} = [1]", "E211"),
            ("for k in 1 {}", "E215"),
        ] {
            if code == "E_PARSE" {
                assert!(parse_module(src).is_err(), "{src}");
            } else {
                rejects(src, code);
            }
        }
    }
}
