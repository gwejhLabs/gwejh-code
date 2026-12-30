//! Package manager: manifest gwejh.json, lockfile gwejh.lock.
//! Sources are local folders or Git URLs. Installing only copies .gw
//! files and the manifest; package code is never executed at install.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::write_stdout;

#[derive(Clone, Debug, PartialEq)]
pub struct Dep { pub version: String, pub source: String }
#[derive(Clone, Debug)]
pub struct Manifest { pub name: String, pub version: String, pub deps: BTreeMap<String, Dep> }

// ---- tiny JSON reader (objects and strings only, all a manifest needs) ----
struct Json<'a> { b: &'a [u8], i: usize }
impl<'a> Json<'a> {
    fn ws(&mut self) { while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() { self.i += 1; } }
    fn peek(&mut self) -> Option<u8> { self.ws(); self.b.get(self.i).copied() }
    fn eat(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) { self.i += 1; Ok(()) } else { Err(format!("E_PKG manifest: expected '{}'", c as char)) }
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = String::new();
        loop {
            let c = *self.b.get(self.i).ok_or("E_PKG manifest: unterminated string")?;
            self.i += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or("E_PKG manifest: bad escape")?;
                    self.i += 1;
                    match e {
                        b'n' => out.push('\n'), b't' => out.push('\t'), b'r' => out.push('\r'),
                        b'"' => out.push('"'), b'\\' => out.push('\\'), b'/' => out.push('/'),
                        b'u' => {
                            let hex = std::str::from_utf8(self.b.get(self.i..self.i + 4).ok_or("E_PKG manifest: bad \\u")?)
                                .map_err(|_| "E_PKG manifest: bad \\u")?;
                            let code = u32::from_str_radix(hex, 16).map_err(|_| "E_PKG manifest: bad \\u")?;
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            self.i += 4;
                        }
                        _ => return Err("E_PKG manifest: bad escape".into()),
                    }
                }
                _ => {
                    let s = std::str::from_utf8(&self.b[self.i - 1..]).map_err(|_| "E_PKG manifest: bad utf8")?;
                    let ch = s.chars().next().ok_or("E_PKG manifest: bad utf8")?;
                    out.push(ch);
                    self.i += ch.len_utf8() - 1;
                }
            }
        }
    }
    fn skip_value(&mut self) -> Result<(), String> {
        match self.peek().ok_or("E_PKG manifest: unexpected end")? {
            b'"' => { self.string()?; }
            b'{' => { self.i += 1; if self.peek() == Some(b'}') { self.i += 1; return Ok(()); }
                loop { self.string()?; self.eat(b':')?; self.skip_value()?;
                    if self.peek() == Some(b',') { self.i += 1; } else { self.eat(b'}')?; break; } } }
            b'[' => { self.i += 1; if self.peek() == Some(b']') { self.i += 1; return Ok(()); }
                loop { self.skip_value()?;
                    if self.peek() == Some(b',') { self.i += 1; } else { self.eat(b']')?; break; } } }
            _ => { while self.i < self.b.len() && !matches!(self.b[self.i], b',' | b'}' | b']') { self.i += 1; } }
        }
        Ok(())
    }
    fn object(&mut self) -> Result<Vec<(String, JsonValue)>, String> {
        self.eat(b'{')?;
        let mut out = Vec::new();
        if self.peek() == Some(b'}') { self.i += 1; return Ok(out); }
        loop {
            let key = self.string()?;
            self.eat(b':')?;
            let value = if self.peek() == Some(b'"') { JsonValue::Str(self.string()?) }
                else if self.peek() == Some(b'{') { JsonValue::Obj(self.object()?) }
                else if self.peek() == Some(b'[') { JsonValue::Arr(self.array()?) }
                else { self.skip_value()?; JsonValue::Other };
            out.push((key, value));
            if self.peek() == Some(b',') { self.i += 1; } else { self.eat(b'}')?; break; }
        }
        Ok(out)
    }
}
impl<'a> Json<'a> {
    fn array(&mut self) -> Result<Vec<JsonValue>, String> {
        self.eat(b'[')?;
        let mut out = Vec::new();
        if self.peek() == Some(b']') { self.i += 1; return Ok(out); }
        loop {
            let value = if self.peek() == Some(b'"') { JsonValue::Str(self.string()?) }
                else if self.peek() == Some(b'{') { JsonValue::Obj(self.object()?) }
                else if self.peek() == Some(b'[') { JsonValue::Arr(self.array()?) }
                else { self.skip_value()?; JsonValue::Other };
            out.push(value);
            if self.peek() == Some(b',') { self.i += 1; } else { self.eat(b']')?; break; }
        }
        Ok(out)
    }
}
enum JsonValue { Str(String), Obj(Vec<(String, JsonValue)>), Arr(Vec<JsonValue>), Other }

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
}
pub fn valid_version(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let mut j = Json { b: text.as_bytes(), i: 0 };
    let obj = j.object()?;
    let mut m = Manifest { name: "app".into(), version: "0.1.0".into(), deps: BTreeMap::new() };
    for (key, value) in obj {
        match (key.as_str(), value) {
            ("name", JsonValue::Str(s)) => m.name = s,
            ("version", JsonValue::Str(s)) => m.version = s,
            ("dependencies", JsonValue::Obj(deps)) => {
                for (name, dep) in deps {
                    if !valid_name(&name) { return Err(format!("E_PKG bad package name '{name}'")); }
                    let dep = match dep {
                        JsonValue::Str(source) => Dep { version: "*".into(), source },
                        JsonValue::Obj(fields) => {
                            let mut d = Dep { version: "*".into(), source: String::new() };
                            for (k, v) in fields {
                                if let JsonValue::Str(s) = v {
                                    if k == "version" { d.version = s.clone(); }
                                    if k == "source" { d.source = s; }
                                }
                            }
                            d
                        }
                        JsonValue::Other | JsonValue::Arr(_) => return Err(format!("E_PKG dependency '{name}' must be a string or object")),
                    };
                    if dep.source.is_empty() { return Err(format!("E_PKG dependency '{name}' has no source")); }
                    if dep.version != "*" && !valid_version(&dep.version) {
                        return Err(format!("E_PKG dependency '{name}' bad version '{}'", dep.version));
                    }
                    m.deps.insert(name, dep);
                }
            }
            _ => {}
        }
    }
    if !valid_name(&m.name) { return Err(format!("E_PKG bad package name '{}'", m.name)); }
    if !valid_version(&m.version) { return Err(format!("E_PKG bad version '{}'", m.version)); }
    Ok(m)
}

fn esc(s: &str) -> String { s.replace('\\', "\\\\").replace('"', "\\\"") }
pub fn render_manifest(m: &Manifest) -> String {
    let mut out = format!("{{\n  \"name\": \"{}\",\n  \"version\": \"{}\",\n  \"dependencies\": {{", esc(&m.name), esc(&m.version));
    for (i, (name, dep)) in m.deps.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&format!("\n    \"{}\": {{ \"version\": \"{}\", \"source\": \"{}\" }}",
            esc(name), esc(&dep.version), esc(&dep.source)));
    }
    if !m.deps.is_empty() { out.push('\n'); }
    out.push_str("  }\n}\n");
    out
}

// ---- SHA-256 (no external crates in this compiler) ----
pub fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
        0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
        0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
        0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
        0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
        0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
        0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
        0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2];
    let mut h: [u32; 8] = [0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([chunk[i*4], chunk[i*4+1], chunk[i*4+2], chunk[i*4+3]]); }
        for i in 16..64 {
            let s0 = w[i-15].rotate_right(7) ^ w[i-15].rotate_right(18) ^ (w[i-15] >> 3);
            let s1 = w[i-2].rotate_right(17) ^ w[i-2].rotate_right(19) ^ (w[i-2] >> 10);
            w[i] = w[i-16].wrapping_add(s0).wrapping_add(w[i-7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) { *slot = slot.wrapping_add(v); }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

fn collect_gw(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("E_IO {e}"))? {
        let entry = entry.map_err(|e| format!("E_IO {e}"))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("E_IO {e}"))?;
        if meta.file_type().is_symlink() { continue; } // never follow links out of a package
        if meta.is_dir() {
            if entry.file_name() == ".git" || entry.file_name() == ".gw-packages" { continue; }
            collect_gw(&path, base, out)?;
        } else if path.extension().is_some_and(|e| e == "gw") {
            out.push(path.strip_prefix(base).map_err(|_| "E_PKG path escape")?.to_path_buf());
        }
    }
    Ok(())
}

fn package_hash(dir: &Path) -> Result<(String, usize), String> {
    let mut files = Vec::new();
    collect_gw(dir, dir, &mut files)?;
    files.sort();
    let mut blob = Vec::new();
    for rel in &files {
        if rel.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err("E_PKG path escape in package".into());
        }
        blob.extend_from_slice(rel.to_string_lossy().as_bytes());
        blob.push(0);
        blob.extend_from_slice(&fs::read(dir.join(rel)).map_err(|e| format!("E_IO {e}"))?);
        blob.push(0);
    }
    Ok((sha256(&blob), files.len()))
}

fn is_git_source(source: &str) -> bool {
    source.starts_with("git+") || source.ends_with(".git")
        || source.starts_with("https://") || source.starts_with("http://")
        || source.starts_with("ssh://") || source.starts_with("git@")
}

fn fetch_source(source: &str, base: &Path) -> Result<PathBuf, String> {
    if !is_git_source(source) {
        let path = if Path::new(source).is_absolute() { PathBuf::from(source) } else { base.join(source) };
        if !path.is_dir() { return Err(format!("E_PKG source '{source}' is not a folder")); }
        return Ok(path);
    }
    let raw = source.strip_prefix("git+").unwrap_or(source);
    let (url, rev, subdir) = match raw.rsplit_once('#') {
        Some((u, r)) => {
            let (rev, sub) = match r.split_once(':') {
                Some((rev, sub)) => (rev, Some(sub)),
                None => (r, None),
            };
            if rev.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/'))
                && sub.is_none_or(|d| !d.is_empty() && !d.contains("..")
                    && d.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/'))) {
                (u, if rev.is_empty() { None } else { Some(rev) }, sub)
            } else { (raw, None, None) }
        }
        _ => (raw, None, None),
    };
    if url.starts_with('-') { return Err("E_PKG bad git url".into()); }
    let tmp = std::env::temp_dir().join(format!("gw-pkg-{}-{}", std::process::id(), sha256(url.as_bytes())[..12].to_string()));
    let _ = fs::remove_dir_all(&tmp);
    let mut cmd = Command::new("git");
    cmd.args(["clone", "--quiet", "--depth", "1"]);
    if let Some(rev) = rev { cmd.args(["--branch", rev]); }
    cmd.arg("--").arg(url).arg(&tmp);
    let status = cmd.status().map_err(|e| format!("E_PKG git not available: {e}"))?;
    if !status.success() { return Err(format!("E_PKG git clone failed for {url}")); }
    match subdir {
        Some(dir) => {
            let sub = tmp.join(dir);
            if !sub.is_dir() { return Err(format!("E_PKG subdir '{dir}' not in {url}")); }
            Ok(sub)
        }
        None => Ok(tmp),
    }
}

#[derive(Clone)]
struct Locked { version: String, source: String, hash: String, files: usize }

fn resolve(
    deps: &BTreeMap<String, Dep>, base: &Path,
    locked: &mut BTreeMap<String, Locked>, depth: usize,
) -> Result<(), String> {
    if depth > 32 { return Err("E_PKG dependency chain too deep".into()); }
    for (name, dep) in deps {
        if let Some(old) = locked.get(name) {
            if dep.version != "*" && old.version != dep.version {
                return Err(format!("E_PKG version conflict for '{name}': {} vs {}", old.version, dep.version));
            }
            continue;
        }
        let src = fetch_source(&dep.source, base)?;
        let manifest_path = src.join("gwejh.json");
        let pkg_manifest = if manifest_path.exists() {
            parse_manifest(&fs::read_to_string(&manifest_path).map_err(|e| format!("E_IO {e}"))?)?
        } else {
            Manifest { name: name.clone(), version: "0.0.0".into(), deps: BTreeMap::new() }
        };
        if dep.version != "*" && pkg_manifest.version != dep.version {
            return Err(format!("E_PKG '{name}' wants version {} but source has {}",
                dep.version, pkg_manifest.version));
        }
        let dst = PathBuf::from(".gw-packages").join(name);
        let _ = fs::remove_dir_all(&dst);
        fs::create_dir_all(&dst).map_err(|e| format!("E_IO {e}"))?;
        let mut files = Vec::new();
        collect_gw(&src, &src, &mut files)?;
        if files.is_empty() { return Err(format!("E_PKG '{name}' has no .gw files")); }
        for rel in &files {
            let target = dst.join(rel);
            if let Some(parent) = target.parent() { fs::create_dir_all(parent).map_err(|e| format!("E_IO {e}"))?; }
            fs::copy(src.join(rel), &target).map_err(|e| format!("E_IO {e}"))?;
        }
        if manifest_path.exists() {
            fs::copy(&manifest_path, dst.join("gwejh.json")).map_err(|e| format!("E_IO {e}"))?;
        }
        let (hash, count) = package_hash(&dst)?;
        locked.insert(name.clone(), Locked {
            version: pkg_manifest.version.clone(), source: dep.source.clone(), hash, files: count,
        });
        // Transitive deps resolve relative to the package source folder.
        resolve(&pkg_manifest.deps, &src, locked, depth + 1)?;
        if is_git_source(&dep.source) { let _ = fs::remove_dir_all(&src); }
    }
    Ok(())
}

fn write_lock(locked: &BTreeMap<String, Locked>) -> Result<(), String> {
    let mut out = String::from("{\n  \"lockfile\": 1,\n  \"packages\": {");
    for (i, (name, l)) in locked.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&format!(
            "\n    \"{}\": {{ \"version\": \"{}\", \"source\": \"{}\", \"sha256\": \"{}\", \"files\": {} }}",
            esc(name), esc(&l.version), esc(&l.source), l.hash, l.files));
    }
    if !locked.is_empty() { out.push('\n'); }
    out.push_str("  }\n}\n");
    fs::write("gwejh.lock", out).map_err(|e| format!("E_IO {e}"))
}

fn read_manifest_file() -> Result<Manifest, String> {
    let text = fs::read_to_string("gwejh.json")
        .map_err(|_| "E_PKG no gwejh.json here; run gw pkg init".to_string())?;
    parse_manifest(&text)
}

fn install() -> Result<BTreeMap<String, Locked>, String> {
    let manifest = read_manifest_file()?;
    fs::create_dir_all(".gw-packages").map_err(|e| format!("E_IO {e}"))?;
    let mut locked = BTreeMap::new();
    resolve(&manifest.deps, Path::new("."), &mut locked, 0)?;
    write_lock(&locked)?;
    Ok(locked)
}


// ---- static registry index (GitHub Pages registry.json) ----
pub struct RegistryEntry {
    pub name: String, pub version: String, pub source: String,
    pub sha256: String, pub description_en: String, pub description_id: String,
}
pub fn registry_url() -> String {
    std::env::var("GW_REGISTRY").unwrap_or_else(|_| {
        "https://gwejhlabs.github.io/gwejh-code/registry.json".to_string()
    })
}
fn fetch_registry() -> Result<Vec<RegistryEntry>, String> {
    let url = registry_url();
    let text = if let Some(path) = url.strip_prefix("file://") {
        fs::read_to_string(path).map_err(|e| format!("E_PKG registry file: {e}"))?
    } else if url.starts_with("https://") || url.starts_with("http://") {
        let out = Command::new("curl")
            .args(["-fsSL", "--max-time", "20", "--max-filesize", "1048576", "--", &url])
            .output().map_err(|e| format!("E_PKG registry needs curl: {e}"))?;
        if !out.status.success() {
            return Err(format!("E_PKG registry fetch failed for {url}"));
        }
        String::from_utf8(out.stdout).map_err(|_| "E_PKG registry is not UTF-8")?
    } else {
        fs::read_to_string(&url).map_err(|e| format!("E_PKG registry file: {e}"))?
    };
    parse_registry(&text)
}
pub fn parse_registry(text: &str) -> Result<Vec<RegistryEntry>, String> {
    let mut j = Json { b: text.as_bytes(), i: 0 };
    let obj = j.object()?;
    let mut entries = Vec::new();
    for (key, value) in obj {
        if key != "packages" { continue; }
        let JsonValue::Arr(items) = value else {
            return Err("E_PKG registry: packages must be an array".into());
        };
        for item in items {
            let JsonValue::Obj(fields) = item else { continue };
            let get = |k: &str| fields.iter().find(|(n, _)| n == k)
                .and_then(|(_, v)| if let JsonValue::Str(s) = v { Some(s.clone()) } else { None })
                .unwrap_or_default();
            let e = RegistryEntry {
                name: get("name"), version: get("version"), source: get("source"),
                sha256: get("sha256"), description_en: get("description_en"),
                description_id: get("description_id"),
            };
            if !valid_name(&e.name) || !valid_version(&e.version) || e.source.is_empty() {
                return Err(format!("E_PKG registry: bad entry '{}'", e.name));
            }
            if e.sha256.len() != 64 || !e.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!("E_PKG registry: '{}' has no valid sha256", e.name));
            }
            entries.push(e);
        }
    }
    Ok(entries)
}

pub fn command(sub: &str, rest: &[String]) -> Result<u8, String> {
    match sub {
        "init" => {
            fs::create_dir_all(".gw-packages").map_err(|e| format!("E_IO {e}"))?;
            if !Path::new("gwejh.json").exists() {
                let m = Manifest { name: "app".into(), version: "0.1.0".into(), deps: BTreeMap::new() };
                fs::write("gwejh.json", render_manifest(&m)).map_err(|e| format!("E_IO {e}"))?;
            }
            write_stdout("initialized .gw-packages/ and gwejh.json\n")?;
            Ok(0)
        }
        "search" => {
            let query = rest.join(" ").to_lowercase();
            let entries = fetch_registry()?;
            let mut shown = 0;
            for e in &entries {
                let hay = format!("{} {} {}", e.name, e.description_en, e.description_id).to_lowercase();
                if query.is_empty() || hay.contains(&query) {
                    if !write_stdout(&format!("{} {} — {}\n", e.name, e.version, e.description_en))? { return Ok(0); }
                    shown += 1;
                }
            }
            if shown == 0 { write_stdout("no packages match\n")?; }
            Ok(0)
        }
        "add" => {
            // gw pkg add NAME           -> resolve from the registry index
            // gw pkg add NAME SOURCE [VERSION] -> explicit source
            let mut want_hash: Option<String> = None;
            let (name, source, version): (String, String, String) = match rest {
                [name] => {
                    let entries = fetch_registry()?;
                    let e = entries.iter().find(|e| &e.name == name)
                        .ok_or_else(|| format!("E_PKG '{name}' not in registry {}; try gw pkg search", registry_url()))?;
                    want_hash = Some(e.sha256.clone());
                    (name.clone(), e.source.clone(), e.version.clone())
                }
                [name, source] => (name.clone(), source.clone(), "*".to_string()),
                [name, source, version] => (name.clone(), source.clone(), version.clone()),
                _ => return Err("E_CLI use gw pkg add NAME [SOURCE [VERSION]]".into()),
            };
            let name = &name;
            if !valid_name(name) { return Err("E_CLI package name must be alphanumeric, - or _".into()); }
            if version != "*" && !valid_version(&version) { return Err(format!("E_CLI bad version '{version}'")); }
            if !Path::new("gwejh.json").exists() { command("init", &[])?; }
            let before = fs::read_to_string("gwejh.json").unwrap_or_default();
            let mut manifest = read_manifest_file()?;
            manifest.deps.insert(name.clone(), Dep { version, source: source.clone() });
            fs::write("gwejh.json", render_manifest(&manifest)).map_err(|e| format!("E_IO {e}"))?;
            let locked = match install() {
                Ok(locked) => locked,
                Err(e) => { let _ = fs::write("gwejh.json", before); return Err(e); }
            };
            let l = &locked[name];
            if let Some(want) = &want_hash {
                if &l.hash != want {
                    let _ = fs::write("gwejh.json", before);
                    let _ = fs::remove_dir_all(PathBuf::from(".gw-packages").join(name));
                    return Err(format!(
                        "E_PKG registry hash mismatch for '{name}': index {want}, downloaded {}; refusing",
                        l.hash));
                }
            }
            write_stdout(&format!("added {name} {} ({} files, sha256 {}) -> .gw-packages/{name}\n",
                l.version, l.files, &l.hash[..16]))?;
            Ok(0)
        }
        "install" => {
            let locked = install()?;
            for (name, l) in &locked { if !write_stdout(&format!("{name} {} sha256 {}\n", l.version, &l.hash[..16]))? { return Ok(0); } }
            write_stdout(&format!("installed {} package(s), lockfile gwejh.lock\n", locked.len()))?;
            Ok(0)
        }
        "verify" => {
            let text = fs::read_to_string("gwejh.lock")
                .map_err(|_| "E_PKG no gwejh.lock; run gw pkg install".to_string())?;
            let mut bad = 0;
            for line in text.lines() {
                let line = line.trim();
                if !line.contains("\"sha256\"") { continue; }
                let name = line.split('"').nth(1).unwrap_or("");
                let want = line.split("\"sha256\": \"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
                let dir = PathBuf::from(".gw-packages").join(name);
                match package_hash(&dir) {
                    Ok((hash, _)) if hash == want => { if !write_stdout(&format!("{name} ok\n"))? { return Ok(0); } }
                    _ => { if !write_stdout(&format!("{name} MISMATCH\n"))? { return Ok(0); } bad += 1; }
                }
            }
            Ok(if bad == 0 { 0 } else { 1 })
        }
        "list" => {
            if let Ok(text) = fs::read_to_string("gwejh.lock") {
                for line in text.lines() {
                    let line = line.trim();
                    if line.contains("\"sha256\"") {
                        let name = line.split('"').nth(1).unwrap_or("");
                        let version = line.split("\"version\": \"").nth(1)
                            .and_then(|s| s.split('"').next()).unwrap_or("");
                        if !write_stdout(&format!("{name} {version}\n"))? { return Ok(0); }
                    }
                }
            } else if let Ok(entries) = fs::read_dir(".gw-packages") {
                for entry in entries.flatten() {
                    if entry.path().is_dir() && !write_stdout(&format!("{}\n", entry.file_name().to_string_lossy()))? { return Ok(0); }
                }
            }
            Ok(0)
        }
        _ => Err("E_CLI use gw pkg init|search [QUERY]|add NAME [SOURCE [VERSION]]|install|verify|list".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sha256_known_vectors() {
        assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    #[test]
    fn registry_parse_requires_hash() {
        let ok = parse_registry(r#"{"registry":1,"packages":[{"name":"gwejh-math","version":"0.1.0","source":"git+https://example.com/x.git#main:packages/gwejh-math","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","description_en":"Math helpers","description_id":"Bantuan matematika"}]}"#).unwrap();
        assert_eq!(ok[0].name, "gwejh-math");
        assert!(parse_registry(r#"{"packages":[{"name":"x","version":"0.1.0","source":"y"}]}"#).is_err());
    }
    #[test]
    fn manifest_roundtrip_and_versions() {
        let m = parse_manifest(r#"{"name":"app","version":"1.2.3","dependencies":{"foo":{"version":"0.2.0","source":"../foo"},"bar":"git+https://example.com/bar.git#v1"}}"#).unwrap();
        assert_eq!(m.deps["foo"].version, "0.2.0");
        assert_eq!(m.deps["bar"].source, "git+https://example.com/bar.git#v1");
        let again = parse_manifest(&render_manifest(&m)).unwrap();
        assert_eq!(again.deps, m.deps);
        assert!(valid_version("1.0.0"));
        assert!(!valid_version("1.0"));
        assert!(!valid_name("../evil"));
    }
}
