use crate::syntax::*;
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Default)]
pub struct Types {
    pub expr: HashMap<usize, Type>,
    pub ret: HashMap<String, Type>,
    pub records: Vec<RecordDecl>,
    pub enums: Vec<EnumDecl>,
    pub signatures: HashMap<String, Vec<Type>>,
    pub coerced: std::collections::HashSet<usize>,
    pub local_calls: HashMap<usize, Type>,
    pub consts: HashMap<String, ConstValue>,
    pub externs: Vec<ExternDecl>,
    /// Closure captures per lambda: (name, type) in slot order.
    pub captures: HashMap<String, Vec<(String, Type)>>,
    /// Locals boxed into heap cells because a closure captures them,
    /// per enclosing function name.
    pub boxed: HashMap<String, Vec<String>>,
    pub checked_fns: std::collections::HashSet<String>,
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
            Type::Void => f.write_str("void"),
        }
    }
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
            | "exit" | "now" | "sleep_ms" | "read_file" | "write_file" | "append_file"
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
            | "tcp_set_nonblocking" | "tcp_port" | "zlib_compress" | "zlib_decompress"
            | "gzip_compress" | "gzip_decompress" | "arena_mark" | "arena_reset"
            | "arena_used" | "term_raw" | "read_key" | "write_str"
            | "regex_match" | "regex_find" | "regex_find_all" | "regex_replace" | "regex_split"
            | "regex_valid" | "split" | "join" | "trim" | "trim_start" | "trim_end" | "lower"
            | "upper" | "replace" | "repeat" | "pad_start" | "pad_end" | "sort" | "reverse"
            | "array_contains" | "array_index" | "unique" | "concat" | "first_opt" | "last_opt"
            | "get_or" | "map_clear" | "map_merge" | "floor" | "ceil" | "round" | "trunc"
            | "sqrt" | "pow" | "abs" | "sign" | "clamp" | "log" | "exp" | "sin" | "cos" | "tan"
            | "asin" | "acos" | "atan" | "atan2" | "pi" | "e" | "rand_int" | "rand_float"
            | "choice" | "shuffle" | "wall_ms" | "format_wib" | "date_parts" | "parse_date"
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
            | "duration_str" | "epoch_from_parts" | "iso8601"
    )
}

fn validate_type(
    ty: &Type,
    pos: usize,
    records: &HashMap<&str, &RecordDecl>,
    enums: &HashMap<&str, &EnumDecl>,
) -> Result<Type, Error> {
    fn inner(
        ty: &Type,
        pos: usize,
        records: &HashMap<&str, &RecordDecl>,
        enums: &HashMap<&str, &EnumDecl>,
        top: bool,
    ) -> Result<Type, Error> {
        Ok(match ty {
            Type::Array(item) => {
                if **item == Type::Void || matches!(**item, Type::Tuple(_)) {
                    return Err(Error::new(pos, "E203", "void/tuple cannot be stored in an array"));
                }
                Type::Array(Box::new(inner(item, pos, records, enums, false)?))
            }
            Type::Map(item) => {
                if **item == Type::Void || matches!(**item, Type::Tuple(_)) {
                    return Err(Error::new(pos, "E203", "void/tuple cannot be stored in a map"));
                }
                Type::Map(Box::new(inner(item, pos, records, enums, false)?))
            }
            Type::Optional(item) => {
                if matches!(**item, Type::Void | Type::Tuple(_) | Type::Optional(_)) {
                    return Err(Error::new(pos, "E203", "optional cannot wrap void, tuple or optional"));
                }
                Type::Optional(Box::new(inner(item, pos, records, enums, false)?))
            }
            Type::Result(ok, err) => {
                if matches!(**ok, Type::Void | Type::Tuple(_)) || matches!(**err, Type::Void | Type::Tuple(_)) {
                    return Err(Error::new(pos, "E203", "result cannot wrap void or tuple"));
                }
                Type::Result(
                    Box::new(inner(ok, pos, records, enums, false)?),
                    Box::new(inner(err, pos, records, enums, false)?),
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
                    out.push(inner(item, pos, records, enums, false)?);
                }
                Type::Tuple(out)
            }
            Type::Func(params, ret) => Type::Func(
                params.iter().map(|p| inner(p, pos, records, enums, false)).collect::<Result<_, _>>()?,
                Box::new(inner(ret, pos, records, enums, false)?),
            ),
            Type::Record(name) if enums.contains_key(name.as_str()) => Type::Enum(name.clone()),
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
    inner(ty, pos, records, enums, true)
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
    let mut ids = HashMap::new();
    // Built-in records for JSON/date/test helpers, unless the program
    // declares its own with the same name.
    let mut owned_decls: Vec<RecordDecl> = decls.to_vec();
    let field = |name: &str, ty: Type| (name.to_string(), ty);
    if !owned_decls.iter().any(|d| d.name == "Json") {
        owned_decls.push(RecordDecl {
            name: "Json".into(),
            fields: vec![
                field("kind", Type::Int), field("b", Type::Bool), field("i", Type::Int),
                field("f", Type::Float), field("s", Type::Str),
                field("arr", Type::Array(Box::new(Type::Record("Json".into())))),
                field("obj", Type::Map(Box::new(Type::Record("Json".into())))),
            ],
            defaults: vec![None; 7],
            methods: Vec::new(),
            pos: 0,
        });
    }
    if !owned_decls.iter().any(|d| d.name == "DateTime") {
        owned_decls.push(RecordDecl {
            name: "DateTime".into(),
            fields: ["year", "month", "day", "hour", "minute", "second", "weekday", "yearday"]
                .iter().map(|n| field(n, Type::Int)).collect(),
            defaults: vec![None; 8],
            methods: Vec::new(),
            pos: 0,
        });
    }
    if !owned_decls.iter().any(|d| d.name == "TestCtx") {
        owned_decls.push(RecordDecl {
            name: "TestCtx".into(),
            fields: vec![field("passed", Type::Int), field("failed", Type::Int)],
            defaults: vec![None; 2],
            methods: Vec::new(),
            pos: 0,
        });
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
            validate_type(ty, decl.pos, &records, &enums)?;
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
        for (name, ty) in &decl.args {
            if seen.contains(&name.as_str()) {
                return Err(Error::new(
                    decl.pos,
                    "E220",
                    format!("extern '{}' repeats parameter '{name}'", decl.name),
                ));
            }
            seen.insert(name);
            if !matches!(ty, Type::Int | Type::Float | Type::Bool | Type::Str) {
                return Err(Error::new(
                    decl.pos,
                    "E220",
                    format!(
                        "extern '{}' parameter '{name}': FFI supports int, float, bool, str, got {ty}",
                        decl.name
                    ),
                ));
            }
        }
        if !matches!(
            decl.ret,
            Type::Int | Type::Float | Type::Bool | Type::Str | Type::Void
        ) {
            return Err(Error::new(
                decl.pos,
                "E220",
                format!(
                    "extern '{}' return: FFI supports int, float, bool, str, void, got {}",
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
            signature.push(validate_type(ty, f.pos, &records, &enums)?);
            let has_default = f.defaults.get(index).is_some_and(|d| d.is_some());
            if has_default { seen_default = true; }
            if seen_default && !has_default && !(f.variadic && index + 1 == f.args.len()) {
                return Err(Error::new(f.pos, "E203", format!("parameter '{name}' without a default cannot follow a default parameter")));
            }
        }
        types.signatures.insert(f.name.clone(), signature);
        if let Some(ty) = &f.ret {
            let ty = validate_type(ty, f.pos, &records, &enums)?;
            types.ret.insert(f.name.clone(), ty);
        }
    }
    if !ids.contains_key("main") {
        return Err(Error::new(0, "E200", "missing main function"));
    }

    let consts = types.consts.clone();
    // Signatures never change during body checking; cloning the whole
    // map per function made checking quadratic in program size.
    let signatures = types.signatures.clone();
    let ctx = CheckCtx {
        program,
        ids: &ids,
        records: &records,
        enums: &enums,
        signatures: &signatures,
        consts: &consts,
        externs: &externs,
    };
    for i in call_order(program, &ids)? {
        // Lambdas are checked at their definition site, where the
        // enclosing scope (and therefore capture types) is known.
        if program[i].name.starts_with("__lambda_") {
            continue;
        }
        check_one(&ctx, &mut types, i)?;
    }
    for i in 0..program.len() {
        check_one(&ctx, &mut types, i)?;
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
}

fn check_one(ctx: &CheckCtx, types: &mut Types, i: usize) -> Result<(), Error> {
    let f = &ctx.program[i];
    if !types.checked_fns.insert(f.name.clone()) {
        return Ok(());
    }
    let known_ret = types.ret.get(&f.name).cloned();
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
    body.types.ret.insert(f.name.clone(), ret);
    Ok(())
}


// Free variable names of a lambda body, in first-use order: names read
// or assigned that are not bound inside the lambda. Scope tracking
// mirrors the checker (no shadowing, locals expire at block end).
fn free_vars(f: &Function, program: &[Function], ids: &HashMap<&str, usize>) -> Vec<String> {
    fn expr(e: &Expr, bound: &mut Vec<String>, out: &mut Vec<String>, program: &[Function], ids: &HashMap<&str, usize>) {
        let mut use_name = |name: &str, bound: &Vec<String>, out: &mut Vec<String>| {
            if !bound.iter().any(|b| b == name) && !out.iter().any(|b| b == name) {
                out.push(name.to_string());
            }
        };
        match &e.kind {
            ExprKind::Var(name) => {
                if name.starts_with("__lambda_") {
                    if let Some(&index) = ids.get(name.as_str()) {
                        for free in free_vars(&program[index], program, ids) {
                            use_name(&free, bound, out);
                        }
                    }
                } else {
                    use_name(name, bound, out)
                }
            }
            ExprKind::Call(name, args) => {
                use_name(name, bound, out);
                for arg in args { expr(arg, bound, out, program, ids); }
            }
            ExprKind::CallExpr(callee, args) => {
                expr(callee, bound, out, program, ids);
                for arg in args { expr(arg, bound, out, program, ids); }
            }
            ExprKind::MethodCall(object, _, args, _) => {
                expr(object, bound, out, program, ids);
                for arg in args { expr(arg, bound, out, program, ids); }
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Template(items) => {
                for item in items { expr(item, bound, out, program, ids); }
            }
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
                expr(a, bound, out, program, ids); expr(b, bound, out, program, ids);
            }
            ExprKind::Choose(a, b, c) => {
                expr(a, bound, out, program, ids); expr(b, bound, out, program, ids); expr(c, bound, out, program, ids);
            }
            ExprKind::Unary(_, a) | ExprKind::Field(a, _) | ExprKind::OptField(a, _)
            | ExprKind::Spread(a) | ExprKind::Try(a) => expr(a, bound, out, program, ids),
            ExprKind::Record(_, fields) => {
                for (_, value) in fields { expr(value, bound, out, program, ids); }
            }
            ExprKind::Map(entries) => {
                for (k, v) in entries { expr(k, bound, out, program, ids); expr(v, bound, out, program, ids); }
            }
            ExprKind::Slice(a, b, c) => {
                expr(a, bound, out, program, ids);
                if let Some(b) = b { expr(b, bound, out, program, ids); }
                if let Some(c) = c { expr(c, bound, out, program, ids); }
            }
            ExprKind::Comprehension(proj, name, source, pred)
            | ExprKind::Reduce(_, proj, name, source, pred) => {
                expr(source, bound, out, program, ids);
                bound.push(name.clone());
                expr(proj, bound, out, program, ids);
                if let Some(pred) = pred { expr(pred, bound, out, program, ids); }
                bound.pop();
            }
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_)
            | ExprKind::Str(_) | ExprKind::NoneLit => {}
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
                        expr(pattern, bound, out, program, ids);
                        block(body, bound, out, program, ids);
                    }
                    block(otherwise, bound, out, program, ids);
                }
                StmtKind::Return(Some(e)) | StmtKind::Expr(e) => expr(e, bound, out, program, ids),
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

// Visit calls inside arguments, conditions and nested blocks as well as direct calls.
fn calls(stmts: &[Stmt], visit: &mut impl FnMut(&str)) {
    fn expr(e: &Expr, visit: &mut impl FnMut(&str)) {
        match &e.kind {
            ExprKind::Call(name, args) => {
                visit(name);
                for arg in args { expr(arg, visit); }
            }
            ExprKind::CallExpr(f, args) => {
                expr(f, visit);
                for arg in args { expr(arg, visit); }
            }
            ExprKind::MethodCall(object, method, args, _) => {
                // Record type unknown here: visit ".method" and let
                // call_order link every record method with that name.
                visit(&format!(".{method}"));
                expr(object, visit);
                for arg in args { expr(arg, visit); }
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Template(items) => {
                for item in items { expr(item, visit); }
            }
            ExprKind::Field(object, _) | ExprKind::OptField(object, _) => expr(object, visit),
            ExprKind::Record(_, fields) => {
                for (_, value) in fields { expr(value, visit); }
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries { expr(key, visit); expr(value, visit); }
            }
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
                expr(a, visit); expr(b, visit);
            }
            ExprKind::Choose(cond, yes, no) => {
                expr(cond, visit); expr(yes, visit); expr(no, visit);
            }
            ExprKind::Reduce(_, projection, _, source, predicate)
            | ExprKind::Comprehension(projection, _, source, predicate) => {
                expr(source, visit);
                if let Some(test) = predicate { expr(test, visit); }
                expr(projection, visit);
            }
            ExprKind::Slice(a, b, c) => {
                expr(a, visit);
                if let Some(b) = b { expr(b, visit); }
                if let Some(c) = c { expr(c, visit); }
            }
            ExprKind::Unary(_, value) | ExprKind::Spread(value) | ExprKind::Try(value) => expr(value, visit),
            ExprKind::Var(name) => visit(name),
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(_)
            | ExprKind::NoneLit => {}
        }
    }
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let(_, _, e) | StmtKind::Expr(e) | StmtKind::Return(Some(e))
            | StmtKind::LetPattern(_, _, e) => expr(e, visit),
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

fn expect(pos: usize, context: &str, want: &Type, got: &Type) -> Result<(), Error> {
    if got != want {
        return Err(Error::new(
            pos,
            "E211",
            format!("{context}: expected {want}, got {got}"),
        ));
    }
    Ok(())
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
}

impl<'a> Body<'a, '_> {
    fn bind(&mut self, name: &'a str, ty: Type, pos: usize) -> Result<(), Error> {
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

    // Both loop forms evaluate their source outside the iteration variable's scope.
    fn iteration<T>(
        &mut self,
        pos: usize,
        name: &'a str,
        source: &'a Expr,
        body: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let item = self.element(source)?;
        self.bind(name, item, pos)?;
        let result = body(self);
        self.locals.remove(name);
        result
    }

    fn field_type(&self, record: &str, field: &str, pos: usize) -> Result<Type, Error> {
        let decl = self.records[record];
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
        expect(e.pos, "default value", want, &got)
    }

    // Locals expire at the block boundary; inferred returns span the entire function.
    fn block(&mut self, stmts: &'a [Stmt]) -> Result<bool, Error> {
        let mut returns = false;
        let mut names = Vec::new();
        for s in stmts {
            if returns {
                return Err(Error::new(s.pos, "E210", "unreachable statement"));
            }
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
                            expect(e.pos, "let annotation", &want, &got)?;
                            want
                        }
                        None => self.value(e)?,
                    };
                    self.bind(name, ty, s.pos)?;
                    names.push(name.as_str());
                }
                StmtKind::Assign(target, op, e) => {
                    let ty = self.tarmap_get(target)?;
                    match op {
                        None => {
                            let got = self.value_expected(e, Some(&ty))?;
                            expect(e.pos, "assignment", &ty, &got)?;
                        }
                        Some(op) => {
                            let got = self.value(e)?;
                            let result = binary_type(op, &ty, &got, s.pos)?;
                            expect(s.pos, "compound assignment", &ty, &result)?;
                        }
                    }
                }
                StmtKind::If(cond, yes, no) => {
                    expect(cond.pos, "if condition", &Type::Bool, &self.value(cond)?)?;
                    let then_returns = self.block(yes)?;
                    let else_returns = self.block(no)?;
                    returns = then_returns && else_returns;
                }
                StmtKind::While(cond, body) => {
                    expect(cond.pos, "while condition", &Type::Bool, &self.value(cond)?)?;
                    self.loop_depth += 1;
                    let result = self.block(body);
                    self.loop_depth -= 1;
                    result?;
                }
                StmtKind::For(name, source, body) => {
                    self.loop_depth += 1;
                    let result = self.iteration(s.pos, name, source, |scope| scope.block(body));
                    self.loop_depth -= 1;
                    result?;
                }
                StmtKind::Break | StmtKind::Continue => {
                    if self.loop_depth == 0 {
                        return Err(Error::new(s.pos, "E210", "break/continue only inside a loop"));
                    }
                }
                StmtKind::ForPair(index_name, name, source, body) => {
                    let item = self.element(source)?;
                    self.bind(index_name, Type::Int, s.pos)?;
                    let bound = self.bind(name, item, s.pos);
                    if let Err(err) = bound {
                        self.locals.remove(index_name.as_str());
                        return Err(err);
                    }
                    self.loop_depth += 1;
                    let result = self.block(body);
                    self.loop_depth -= 1;
                    self.locals.remove(index_name.as_str());
                    self.locals.remove(name.as_str());
                    result?;
                }
                StmtKind::Match(subject, cases, otherwise) => {
                    let subject_ty = self.value(subject)?;
                    if matches!(subject_ty, Type::Void | Type::Func(..)) {
                        return Err(Error::new(subject.pos, "E211", format!("cannot match on {subject_ty}")));
                    }
                    let mut all_return = !otherwise.is_empty();
                    for (pattern, body) in cases {
                        let got = self.value_expected(pattern, Some(&subject_ty))?;
                        expect(pattern.pos, "match case", &subject_ty, &got)?;
                        all_return &= self.block(body)?;
                    }
                    if !otherwise.is_empty() {
                        all_return &= self.block(otherwise)?;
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
                    self.bind(name, inner, s.pos)?;
                    let then_returns = self.block(yes);
                    self.locals.remove(name.as_str());
                    let then_returns = then_returns?;
                    let else_returns = self.block(no)?;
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
                    if let Some(want) = &self.ret {
                        expect(pos, "return", want, &ty)?;
                    } else {
                        self.ret = Some(ty);
                    }
                    returns = true;
                }
                StmtKind::Expr(e) => {
                    self.expr(e)?;
                }
            }
        }
        for name in names {
            self.locals.remove(name);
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
                    self.types.expr.insert(e.pos, want.clone());
                    return Ok(want.clone());
                }
                (Type::Optional(_), ExprKind::Var(name)) if name == "none"
                    && !self.locals.contains_key(name.as_str()) => {
                    self.types.expr.insert(e.pos, want.clone());
                    return Ok(want.clone());
                }
                (Type::Optional(inner), _) => {
                    let got = self.expr_expected(e, Some(inner))?;
                    if got == **inner {
                        self.types.coerced.insert(e.pos);
                        self.types.expr.insert(e.pos, want.clone());
                        return Ok(want.clone());
                    }
                    if got == *want {
                        return Ok(got);
                    }
                    return Err(Error::new(e.pos, "E211", format!("expected {want}, got {got}")));
                }
                (Type::Result(ok, _), ExprKind::Call(name, args)) if name == "ok" && args.len() == 1 => {
                    let got = self.value_expected(&args[0], Some(ok))?;
                    expect(args[0].pos, "ok value", ok, &got)?;
                    self.types.expr.insert(e.pos, want.clone());
                    return Ok(want.clone());
                }
                (Type::Result(_, err), ExprKind::Call(name, args)) if name == "err" && args.len() == 1 => {
                    let got = self.value_expected(&args[0], Some(err))?;
                    expect(args[0].pos, "err value", err, &got)?;
                    self.types.expr.insert(e.pos, want.clone());
                    return Ok(want.clone());
                }
                _ => {}
            }
        }
        let ty = match (&e.kind, expected) {
            (ExprKind::Map(entries), Some(Type::Map(value_ty))) => {
                for (key, value) in entries {
                    expect(key.pos, "map key", &Type::Str, &self.value(key)?)?;
                    let got = self.value_expected(value, Some(value_ty))?;
                    expect(value.pos, "map value", value_ty, &got)?;
                }
                Type::Map(value_ty.clone())
            }
            (ExprKind::Array(items), Some(Type::Array(item_ty))) => {
                for item in items {
                    if let ExprKind::Spread(inner) = &item.kind {
                        let want = Type::Array(item_ty.clone());
                        let got = self.value_expected(inner, Some(&want))?;
                        expect(inner.pos, "spread element", &want, &got)?;
                        self.types.expr.insert(item.pos, want);
                    } else {
                        let got = self.value_expected(item, Some(item_ty))?;
                        expect(item.pos, "array element", item_ty, &got)?;
                    }
                }
                Type::Array(item_ty.clone())
            }
            (ExprKind::Choose(cond, yes, no), Some(want)) if *want != Type::Void => {
                expect(cond.pos, "ternary condition", &Type::Bool, &self.value(cond)?)?;
                let got = self.value_expected(yes, Some(want))?;
                expect(yes.pos, "ternary branches", want, &got)?;
                let got = self.value_expected(no, Some(want))?;
                expect(no.pos, "ternary branches", want, &got)?;
                want.clone()
            }
            _ => return self.expr(e),
        };
        self.types.expr.insert(e.pos, ty.clone());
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
                let container_ty = self.types.expr.get(&container.pos).cloned();
                let ty = self.value(e)?;
                // value() just recorded the container type.
                let container_ty = container_ty
                    .or_else(|| self.types.expr.get(&container.pos).cloned())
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
        use Type::*;
        let ty = match &e.kind {
            ExprKind::Int(_) => Int,
            ExprKind::Float(_) => Float,
            ExprKind::Bool(_) => Bool,
            ExprKind::Str(_) => Str,
            ExprKind::Var(name) => {
                if name == "none" && !self.locals.contains_key(name.as_str())
                    && !self.consts.contains_key(name.as_str()) && !self.ids.contains_key(name.as_str())
                {
                    return Err(Error::new(e.pos, "E211", "none needs an optional type, as in let x: int? = none"));
                }
                if self.locals.contains_key(name.as_str()) || self.consts.contains_key(name.as_str()) {
                    self.local(name, e.pos)?
                } else if self.ids.contains_key(name.as_str()) {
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
                        let ctx = CheckCtx {
                            program: self.program,
                            ids: self.ids,
                            records: self.records,
                            enums: self.enums,
                            signatures: self.signatures,
                            consts: self.consts,
                            externs: self.externs,
                        };
                        let index = self.ids[name.as_str()];
                        check_one(&ctx, self.types, index)?;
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
            ExprKind::Comprehension(projection, name, source, predicate) => {
                let projected = self.iteration(e.pos, name, source, |scope| {
                    if let Some(test) = predicate {
                        expect(test.pos, "comprehension filter", &Bool, &scope.value(test)?)?;
                    }
                    scope.value(projection)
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
                            self.types.expr.insert(element.pos, Array(Box::new(item.clone())));
                        }
                        continue;
                    }
                    if let ExprKind::Spread(inner) = &element.kind {
                        let want = Array(Box::new(item.clone()));
                        let got = self.value_expected(inner, Some(&want))?;
                        expect(inner.pos, "spread element", &want, &got)?;
                        self.types.expr.insert(element.pos, want);
                    } else {
                        let got = self.value_expected(element, Some(&item))?;
                        expect(element.pos, "array element", &item, &got)?;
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
                    expect(key.pos, "map key", &Str, &self.value(key)?)?;
                    if seed.is_some_and(|(_, seed_value)| std::ptr::eq(value, seed_value)) {
                        continue;
                    }
                    let got = self.value_expected(value, Some(&value_ty))?;
                    expect(value.pos, "map value", &value_ty, &got)?;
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
                for (field, value) in fields {
                    let want = self.field_type(name, field, value.pos)?;
                    if fields.iter().filter(|(f, _)| f == field).count() > 1 {
                        return Err(Error::new(value.pos, "E217", format!("record '{name}' field '{field}' given twice")));
                    }
                    let got = self.value_expected(value, Some(&want))?;
                    expect(value.pos, &format!("field '{field}'"), &want, &got)?;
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
                            self.types.expr.insert(object.pos, Enum(name.clone()));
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
                        Record(record) => Optional(Box::new(self.field_type(&record.clone(), field, e.pos)?)),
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
                    expect(start.pos, "slice start", &Int, &self.value(start)?)?;
                }
                if let Some(end) = end {
                    expect(end.pos, "slice end", &Int, &self.value(end)?)?;
                }
                container_ty
            }
            ExprKind::Index(container, index) => {
                let container_ty = self.value(container)?;
                match container_ty {
                    Bytes => {
                        expect(index.pos, "bytes index", &Int, &self.value(index)?)?;
                        Int
                    }
                    Array(item) => {
                        expect(index.pos, "array index", &Int, &self.value(index)?)?;
                        *item
                    }
                    Map(value_ty) => {
                        expect(index.pos, "map key", &Str, &self.value(index)?)?;
                        *value_ty
                    }
                    Tuple(items) => {
                        let ExprKind::Int(n) = index.kind else {
                            return Err(Error::new(index.pos, "E215", "tuple index must be a literal, as in pair[0]"));
                        };
                        self.types.expr.insert(index.pos, Int);
                        items.get(n as usize).cloned().ok_or_else(|| {
                            Error::new(index.pos, "E215", format!("tuple has {} values, index {n} is out of range", items.len()))
                        })?
                    }
                    Str => {
                        expect(index.pos, "str index", &Int, &self.value(index)?)?;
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
                    self.types.expr.insert(right.pos, a.clone());
                    a
                } else {
                    let got = self.value_expected(right, Some(&inner))?;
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
                expect(cond.pos, "ternary condition", &Bool, &self.value(cond)?)?;
                // An empty literal branch takes the other branch's type.
                if empty_literal(yes) && !empty_literal(no) {
                    let ty = self.value(no)?;
                    let got = self.value_expected(yes, Some(&ty))?;
                    expect(yes.pos, "ternary branches", &ty, &got)?;
                    ty
                } else if is_none_expr(yes) && !is_none_expr(no) {
                    let ty = self.value(no)?;
                    let want = Optional(Box::new(ty.clone()));
                    // Re-check no-branch as optional so emit wraps it.
                    let got = self.value_expected(no, Some(&want))?;
                    expect(no.pos, "ternary branches", &want, &got)?;
                    self.types.expr.insert(yes.pos, want.clone());
                    want
                } else {
                    let ty = self.value(yes)?;
                    if is_none_expr(no) {
                        let want = Optional(Box::new(ty));
                        let got = self.value_expected(yes, Some(&want))?;
                        expect(yes.pos, "ternary branches", &want, &got)?;
                        self.types.expr.insert(no.pos, want.clone());
                        want
                    } else {
                        let got = self.value_expected(no, Some(&ty))?;
                        if got == ty {
                            ty
                        } else if let Optional(inner) = &got {
                            if **inner == ty {
                                let want = got.clone();
                                let got_yes = self.value_expected(yes, Some(&want))?;
                                expect(yes.pos, "ternary branches", &want, &got_yes)?;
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
                        expect(test.pos, "reduction filter", &Bool, &scope.value(test)?)?;
                    }
                    let ty = scope.value(projection)?;
                    if !matches!(ty, Int | Float) {
                        return Err(Error::new(
                            projection.pos,
                            "E211",
                            format!("reduction value: expected int or float, got {ty}"),
                        ));
                    }
                    Ok(ty)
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
                    expect(arg.pos, "argument", want, &got)?;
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
                let full = format!("{record}.{method}");
                let Some(&i) = self.ids.get(full.as_str()) else {
                    let decl = &self.records[record.as_str()];
                    return Err(Error::new(e.pos, "E217", format!(
                        "record '{record}' has no method '{method}' (methods: {})",
                        if decl.methods.is_empty() { "none".into() } else { decl.methods.join(", ") }
                    )));
                };
                let ret = self.call_user(e.pos, i, args, Some(object))?;
                if wrap_optional {
                    if ret == Void {
                        return Err(Error::new(e.pos, "E212", "optional method call cannot return void"));
                    }
                    Optional(Box::new(ret))
                } else { ret }
            }
        };
        self.types.expr.insert(e.pos, ty.clone());
        Ok(ty)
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
                    expect(inner.pos, "spread argument", &want, &got)?;
                    self.types.expr.insert(arg.pos, want);
                    param_index = fixed + 1;
                } else if let ExprKind::Array(items) = &inner.kind {
                    for item in items {
                        if param_index >= params.len() {
                            return Err(Error::new(item.pos, "E207", format!("too many arguments for '{}'", f.name)));
                        }
                        let want = params[param_index].clone();
                        let got = self.value_expected(item, Some(&want))?;
                        expect(item.pos, "argument", &want, &got)?;
                        param_index += 1;
                    }
                    self.types.expr.insert(arg.pos, Type::Array(Box::new(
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
                expect(arg.pos, &format!("argument '{}'", f.args[skip + param_index].0), &want, &got)?;
                param_index += 1;
            } else if f.variadic {
                let Type::Array(item) = &params[fixed] else { unreachable!() };
                let want = (**item).clone();
                let got = self.value_expected(arg, Some(&want))?;
                expect(arg.pos, "rest argument", &want, &got)?;
                param_index += 1;
            } else {
                return Err(Error::new(arg.pos, "E207", format!("too many arguments for '{}'", f.name)));
            }
        }
        if param_index < required {
            return Err(Error::new(pos, "E207", format!("'{}' expects at least {required} arguments", f.name)));
        }
        Ok(self.types.ret[f.name.as_str()].clone())
    }

    fn call(&mut self, pos: usize, name: &str, args: &'a [Expr]) -> Result<Type, Error> {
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
        if let Some(&i) = self.ids.get(name) {
            return self.call_user(pos, i, args, None);
        }
        if let Some(decl) = self.externs.get(name) {
            if args.len() != decl.args.len() {
                return Err(arity(&decl.args.len().to_string()));
            }
            for ((param, want), arg) in decl.args.iter().zip(args) {
                let got = self.value_expected(arg, Some(want))?;
                expect(arg.pos, &format!("argument '{param}'"), want, &got)?;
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
        if !builtin(name) {
            // Calling a local function value by name: cb(x)
            if let Some(ty) = self.locals.get(name).cloned() {
                if !matches!(ty, Func(..)) && builtin(name) {
                    // Local variable shadows the name but is not callable:
                    // split(...) still means the builtin.
                } else {
                let Func(params, ret) = &ty else {
                    return Err(Error::new(pos, "E206", format!("cannot call {ty}; only a function value")));
                };
                let (params, ret) = (params.clone(), (**ret).clone());
                if args.len() != params.len() {
                    return Err(arity(&params.len().to_string()));
                }
                for (arg, want) in args.iter().zip(&params) {
                    let got = self.value_expected(arg, Some(want))?;
                    expect(arg.pos, "argument", want, &got)?;
                }
                self.types.local_calls.insert(pos, ty);
                return Ok(ret);
                }
            }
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
            expect(args[0].pos, name, &fds, &self.value_expected(&args[0], Some(&fds))?)?;
            expect(args[1].pos, name, &Int, &self.value(&args[1])?)?;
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
            expect(args[0].pos, name, &Bytes, &self.value(&args[0])?)?;
            if args.len() == 2 {
                expect(args[1].pos, name, &Int, &self.value(&args[1])?)?;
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
            expect(args[0].pos, name, &Bool, &self.value(&args[0])?)?;
            if args.len() == 2 { expect(args[1].pos, name, &Str, &self.value(&args[1])?)?; }
            return Ok(Void);
        }
        if name == "assert_eq" {
            if args.len() != 2 && args.len() != 3 { return Err(arity("2 or 3")); }
            let a = self.value(&args[0])?;
            let got = self.value_expected(&args[1], Some(&a))?;
            expect(args[1].pos, name, &a, &got)?;
            if args.len() == 3 { expect(args[2].pos, name, &Str, &self.value(&args[2])?)?; }
            return Ok(Void);
        }
        if name == "format" {
            if args.is_empty() { return Err(arity("at least 1")); }
            expect(args[0].pos, name, &Str, &self.value(&args[0])?)?;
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
                    if index + 1 >= args.len() {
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
            expect(args[1].pos, name, &inner, &got)?;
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
            for arg in args { expect(arg.pos, name, &Str, &self.value(arg)?)?; }
            return Ok(ret);
        }
        if name == "split" {
            if args.len() != 2 { return Err(arity("2")); }
            for arg in args { expect(arg.pos, name, &Str, &self.value(arg)?)?; }
            return Ok(Array(Box::new(Str)));
        }
        if name == "join" {
            if args.len() != 2 { return Err(arity("2")); }
            let want = Array(Box::new(Str));
            expect(args[0].pos, name, &want, &self.value_expected(&args[0], Some(&want))?)?;
            expect(args[1].pos, name, &Str, &self.value(&args[1])?)?;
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
            expect(args[1].pos, name, &item, &got)?;
            return Ok(if name == "array_contains" { Bool } else { Int });
        }
        if name == "concat" {
            if args.len() != 2 { return Err(arity("2")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Array(_)) {
                return Err(Error::new(args[0].pos, "E211", format!("concat expects arrays, got {ty}")));
            }
            let got = self.value_expected(&args[1], Some(&ty))?;
            expect(args[1].pos, name, &ty, &got)?;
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
            expect(args[1].pos, name, &Int, &self.value(&args[1])?)?;
            let got = self.value_expected(&args[2], Some(&item))?;
            expect(args[2].pos, name, &item, &got)?;
            return Ok(item);
        }
        if name == "map_merge" {
            if args.len() != 2 { return Err(arity("2")); }
            let ty = self.value(&args[0])?;
            if !matches!(ty, Map(_)) {
                return Err(Error::new(args[0].pos, "E211", format!("map_merge expects maps, got {ty}")));
            }
            let got = self.value_expected(&args[1], Some(&ty))?;
            expect(args[1].pos, name, &ty, &got)?;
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
            expect(args[0].pos, name, &argv_ty, &self.value_expected(&args[0], Some(&argv_ty))?)?;
            let rest = if name == "run_cmd" { &args[1..] } else {
                expect(args[1].pos, name, &Str, &self.value(&args[1])?)?;
                &args[2..]
            };
            for arg in rest { expect(arg.pos, name, &Int, &self.value(arg)?)?; }
            return Ok(Tuple(vec![Int, Str, Str]));
        }
        // Fixed-signature builtins: (argument types, return type).
        let fixed: Option<(&[Type], Type)> = match name {
            "args" => Some((&[], Array(Box::new(Str)))),
            "arena_mark" | "arena_used" => Some((&[], Int)),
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
            "format_wib" => Some((&[Int], Str)),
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
                expect(arg.pos, name, ty, &self.value(arg)?)?;
            }
            return Ok(ret);
        }
        if matches!(name, "trim" | "trim_start" | "trim_end" | "lower" | "upper" | "json_escape"
            | "url_encode" | "url_decode" | "path_basename" | "path_dirname" | "path_extname") {
            if args.len() != 1 { return Err(arity("1")); }
            expect(args[0].pos, name, &Str, &self.value(&args[0])?)?;
            return Ok(Str);
        }
        if name == "env_get" {
            if args.len() != 2 { return Err(arity("2")); }
            for arg in args { expect(arg.pos, name, &Str, &self.value(arg)?)?; }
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
            for arg in &args[1..] { expect(arg.pos, name, &ty, &self.value(arg)?)?; }
            return Ok(ty);
        }
        if name == "epoch_from_parts" {
            if args.len() != 7 { return Err(arity("7")); }
            for arg in args { expect(arg.pos, name, &Int, &self.value(arg)?)?; }
            return Ok(Array(Box::new(Int)));
        }
        if name == "input" && args.len() == 1 {
            expect(args[0].pos, name, &Str, &self.value(&args[0])?)?;
            return Ok(Str);
        }
        let accepts_pair = matches!(name, "range" | "min" | "max");
        if accepts_pair && args.len() == 2 {
            if name == "range" {
                for arg in args {
                    expect(arg.pos, name, &Int, &self.value(arg)?)?;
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
            expect(args[1].pos, name, &first, &self.value(&args[1])?)?;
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
            expect(args[1].pos, name, &Str, &self.value(&args[1])?)?;
            if name == "map_get" {
                let got = self.value_expected(&args[2], Some(&value_ty))?;
                expect(args[2].pos, "map_get default", &value_ty, &got)?;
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
                expect(args[0].pos, name, &want, &got)?;
                return Ok(want);
            }
            let base = self.value(&args[0])?;
            match &base {
                Bytes => {
                    expect(args[1].pos, name, &Int, &self.value(&args[1])?)?;
                    return Ok(Bytes);
                }
                Array(item) => {
                    let item = (**item).clone();
                    let got = self.value_expected(&args[1], Some(&item))?;
                    expect(args[1].pos, name, &item, &got)?;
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
                expect(arg.pos, name, &Int, &self.value(arg)?)?;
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
                expect(args[0].pos, "range", &Int, &arg)?;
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
            assert_eq!(types.expr[&src.find(text).unwrap()], ty, "{text}");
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
        assert_eq!(types.expr[&src.find("sum(").unwrap()], Type::Int);
        assert_eq!(types.expr[&src.find("keep(").unwrap()], Type::Bool);
        assert_eq!(types.expr[&src.find("word)").unwrap()], Type::Str);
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
             print(cbrt(27.0) + float(strcmp(\"a\", \"b\")))",
        )
        .unwrap();
        assert_eq!(types.externs.len(), 2);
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
