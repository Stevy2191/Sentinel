//! The API's own description, as the assistants' tools use it: which
//! operation a request is, what it takes, written the way TypeScript would,
//! and whether a body fits.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::LazyLock;

use serde_json::{Map, Value};

use super::catalog::{self, Class};

/// Below this, everything the assistants can reach.
pub const BASE: &str = "/api/v2";
/// How deep a description goes into what is inside something.
const DEEP: usize = 6;
/// Most problems named in a body.
const MAX_WRONG: usize = 12;

/// A value of the path or the query.
#[derive(Debug, Clone)]
pub struct Param {
    /// Its name.
    pub name: String,
    /// In the path; else in the query.
    pub in_path: bool,
    /// It cannot be left out.
    pub required: bool,
    /// What it is.
    pub about: String,
    schema: Value,
}

/// One thing the API can do.
#[derive(Debug, Clone)]
pub struct Operation {
    /// `METHOD /path`, below `/api/v2`.
    pub key: String,
    /// What an assistant may do with it.
    pub class: Class,
    /// `GET`, `POST`, ...
    pub method: String,
    /// Its path, with `{names}`.
    pub path: String,
    /// What it does, in a sentence.
    pub summary: String,
    /// More about it.
    pub about: String,
    /// The part of the API it belongs to.
    pub tag: String,
    /// What the path and the query take.
    pub params: Vec<Param>,
    /// The body it takes.
    pub body: Option<Value>,
    /// The body cannot be left out.
    pub needs_body: bool,
    answer: Option<Value>,
}

/// Everything the API can do.
#[derive(Debug, Default)]
pub struct Spec {
    /// The operations, by key.
    pub operations: BTreeMap<String, Operation>,
    schemas: Map<String, Value>,
}

/// The API of this build.
pub static SPEC: LazyLock<Spec> =
    LazyLock::new(|| Spec::new(&serde_json::to_value(crate::api::openapi()).unwrap_or_default()));

fn text(v: &Value) -> String {
    // Doc comments are wrapped; a reader does not want to see where.
    v.as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn json_schema(v: &Value) -> Option<Value> {
    v["content"]["application/json"].get("schema").cloned()
}

/// A whole segment such as `{id}`.
fn is_name(segment: &str) -> bool {
    segment.starts_with('{') && segment.ends_with('}')
}

/// The step and the field of `{step1.id}`: something an earlier step will
/// have made.
pub fn reference(text: &str) -> Option<(usize, &str)> {
    let (step, field) = text.strip_prefix("{step")?.strip_suffix('}')?.split_once('.')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let step = step.parse().ok().filter(|n| *n > 0)?;
    (!field.is_empty() && field.chars().all(plain)).then_some((step, field))
}

impl Spec {
    fn new(doc: &Value) -> Self {
        let mut operations = BTreeMap::new();
        for (full, item) in doc["paths"].as_object().into_iter().flatten() {
            let path = full.strip_prefix(BASE).unwrap_or(full);
            for (method, op) in item.as_object().into_iter().flatten() {
                let method = method.to_uppercase();
                let key = format!("{method} {path}");
                // What nobody sorted is not there for an assistant.
                let Some(class) = catalog::class(&key) else {
                    continue;
                };
                let params = op["parameters"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|p| Param {
                        name: text(&p["name"]),
                        in_path: p["in"] == "path",
                        required: p["required"] == true,
                        about: text(&p["description"]),
                        schema: p["schema"].clone(),
                    })
                    .collect();
                let answer = op["responses"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .find(|(status, _)| status.starts_with('2'))
                    .and_then(|(_, r)| json_schema(r));
                operations.insert(
                    key.clone(),
                    Operation {
                        key,
                        class,
                        method,
                        path: path.to_owned(),
                        summary: text(&op["summary"]),
                        about: text(&op["description"]),
                        tag: text(&op["tags"][0]),
                        params,
                        body: json_schema(&op["requestBody"]),
                        needs_body: op["requestBody"]["required"] == true,
                        answer,
                    },
                );
            }
        }
        Self {
            operations,
            schemas: doc["components"]["schemas"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
        }
    }

    /// The operation behind a real path such as `/hosts/12/services`, picked
    /// like the server's router does: fixed words win over names. `None`
    /// for what does not exist, and for a path that is not plain.
    pub fn find(&self, method: &str, path: &str) -> Option<&Operation> {
        let segments: Vec<&str> = path.strip_prefix('/')?.split('/').collect();
        let plain = |s: &&str| {
            reference(s).is_some()
                || (!s.is_empty()
                    && *s != "."
                    && *s != ".."
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~%:@+,!$'()*=".contains(&b)))
        };
        if !segments.iter().all(plain) {
            return None;
        }
        self.operations
            .values()
            .filter(|op| op.method == method)
            .filter_map(|op| {
                let names: Vec<&str> = op.path.strip_prefix('/')?.split('/').collect();
                let fits = names.len() == segments.len()
                    && names.iter().zip(&segments).all(|(n, s)| is_name(n) || n == s);
                // Of two that fit, the one whose fixed word comes first.
                fits.then(|| (names.iter().map(|n| !is_name(n)).collect::<Vec<_>>(), op))
            })
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, op)| op)
    }

    /// What a `$ref` stands for, and its name.
    fn resolve<'a>(&'a self, schema: &'a Value) -> (&'a Value, Option<&'a str>) {
        match schema["$ref"].as_str().and_then(|r| r.rsplit('/').next()) {
            Some(name) => (self.schemas.get(name).unwrap_or(&Value::Null), Some(name)),
            None => (schema, None),
        }
    }

    /// The fields of an object, those it is put together from included.
    pub fn fields(&self, schema: &Value) -> BTreeMap<String, Value> {
        let (schema, _) = self.resolve(schema);
        let mut out = BTreeMap::new();
        for part in ["allOf", "oneOf", "anyOf"] {
            for s in schema[part].as_array().into_iter().flatten() {
                out.extend(self.fields(s));
            }
        }
        for (k, v) in schema["properties"].as_object().into_iter().flatten() {
            out.insert(k.clone(), v.clone());
        }
        out
    }

    /// How to call an operation, in few words: what it takes and answers.
    pub fn describe(&self, op: &Operation) -> String {
        let mut out = format!("{}\n{}", op.key, op.summary);
        if !op.about.is_empty() {
            let _ = write!(out, " {}", op.about);
        }
        for (title, in_path) in [("path", true), ("query", false)] {
            let of: Vec<&Param> = op.params.iter().filter(|p| p.in_path == in_path).collect();
            if of.is_empty() {
                continue;
            }
            let _ = write!(out, "\n\n{title}:");
            for p in of {
                let _ = write!(
                    out,
                    "\n  {}{}: {}",
                    p.name,
                    if p.required { "" } else { "?" },
                    self.shape(&p.schema, 1, &mut Vec::new())
                );
                if !p.about.is_empty() {
                    let _ = write!(out, "  // {}", p.about);
                }
            }
        }
        if let Some(body) = &op.body {
            let _ = write!(out, "\n\nbody: {}", self.shape(body, 0, &mut Vec::new()));
        }
        if let Some(answer) = &op.answer {
            let _ = write!(out, "\n\nanswer: {}", self.shape(answer, 0, &mut Vec::new()));
        }
        out
    }

    /// A schema as TypeScript would write it, with its comments.
    fn shape<'a>(&'a self, schema: &'a Value, indent: usize, inside: &mut Vec<&'a str>) -> String {
        let (s, name) = self.resolve(schema);
        if let Some(name) = name {
            if inside.contains(&name) || inside.len() >= DEEP {
                return name.to_owned();
            }
            inside.push(name);
        }
        let out = self.shape_of(s, indent, inside);
        if name.is_some() {
            inside.pop();
        }
        out
    }

    fn shape_of<'a>(&'a self, s: &'a Value, indent: usize, inside: &mut Vec<&'a str>) -> String {
        if let Some(words) = s["enum"].as_array() {
            return words.iter().map(Value::to_string).collect::<Vec<_>>().join(" | ");
        }
        if let Some(word) = s.get("const") {
            return word.to_string();
        }
        for (key, with) in [("oneOf", " | "), ("anyOf", " | "), ("allOf", " & ")] {
            if let Some(parts) = s[key].as_array() {
                let mut parts: Vec<String> = parts.iter().map(|p| self.shape(p, indent, inside)).collect();
                if s["properties"].is_object() {
                    parts.push(self.object(s, indent, inside));
                }
                return parts.join(with);
            }
        }
        let kinds: Vec<&str> = match &s["type"] {
            Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
            Value::String(kind) => vec![kind],
            _ => return "any".to_owned(),
        };
        kinds
            .into_iter()
            .map(|kind| match kind {
                "object" => self.object(s, indent, inside),
                "array" => {
                    let of = self.shape(&s["items"], indent, inside);
                    if of.contains(" | ") || of.contains(" & ") {
                        format!("({of})[]")
                    } else {
                        format!("{of}[]")
                    }
                }
                other => other.to_owned(),
            })
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn object<'a>(&'a self, s: &'a Value, indent: usize, inside: &mut Vec<&'a str>) -> String {
        let Some(fields) = s["properties"].as_object().filter(|f| !f.is_empty()) else {
            return match s.get("additionalProperties") {
                Some(of) if of.is_object() => {
                    format!("{{ [key: string]: {} }}", self.shape(of, indent, inside))
                }
                _ => "object".to_owned(),
            };
        };
        let pad = "  ".repeat(indent + 1);
        let mut out = "{".to_owned();
        for (name, f) in fields {
            let needed = s["required"]
                .as_array()
                .is_some_and(|r| r.iter().any(|n| n == name));
            let _ = write!(
                out,
                "\n{pad}{name}{}: {}",
                if needed { "" } else { "?" },
                self.shape(f, indent + 1, inside)
            );
            let about = [&f["description"], &f["oneOf"][0]["description"]]
                .into_iter()
                .map(text)
                .find(|t| !t.is_empty());
            if let Some(about) = about {
                let _ = write!(out, "  // {about}");
            }
        }
        let _ = write!(out, "\n{}}}", "  ".repeat(indent));
        out
    }

    /// What is wrong with a body, as `where: what`; empty when it fits.
    /// `{step1.id}` fits everywhere.
    pub fn check(&self, schema: &Value, value: &Value) -> Vec<String> {
        let mut wrong = Vec::new();
        self.check_at(schema, value, "", &mut wrong);
        wrong.truncate(MAX_WRONG);
        wrong
    }

    fn check_at(&self, schema: &Value, value: &Value, at: &str, wrong: &mut Vec<String>) {
        let (s, _) = self.resolve(schema);
        if value.as_str().is_some_and(|v| reference(v).is_some()) {
            return;
        }
        let place = if at.is_empty() { "the body" } else { at };
        if let Some(words) = s["enum"].as_array() {
            if !words.contains(value) {
                let words: Vec<String> = words.iter().map(Value::to_string).collect();
                wrong.push(format!("{place}: {value} is not one of {}", words.join(", ")));
            }
            return;
        }
        if let Some(word) = s.get("const") {
            if word != value {
                wrong.push(format!("{place}: has to be {word}"));
            }
            return;
        }
        if let Some(one) = s["oneOf"].as_array().or_else(|| s["anyOf"].as_array()) {
            self.check_one_of(one, value, at, wrong);
            return;
        }
        if let Some(all) = s["allOf"].as_array() {
            for part in all {
                let mut of = Vec::new();
                self.check_at(part, value, at, &mut of);
                // Each part only knows its own fields; the whole is looked at below.
                wrong.extend(of.into_iter().filter(|w| !w.ends_with(UNKNOWN)));
            }
            self.unknown(&self.fields(s), value, at, wrong);
            return;
        }
        let kinds: Vec<&str> = match &s["type"] {
            Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
            Value::String(kind) => vec![kind],
            _ => return,
        };
        let is = |kind: &&str| match *kind {
            "null" => value.is_null(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "array" => value.is_array(),
            "object" => value.is_object(),
            _ => true,
        };
        if !kinds.iter().any(is) {
            wrong.push(format!("{place}: has to be {}", kinds.join(" or ")));
            return;
        }
        if let (Some(n), Some(min)) = (value.as_f64(), s["minimum"].as_f64())
            && n < min
        {
            wrong.push(format!("{place}: has to be {min} or more"));
        }
        if let (Some(n), Some(max)) = (value.as_f64(), s["maximum"].as_f64())
            && n > max
        {
            wrong.push(format!("{place}: has to be {max} or less"));
        }
        match value {
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.check_at(&s["items"], item, &format!("{at}[{i}]"), wrong);
                }
            }
            Value::Object(map) => {
                for name in s["required"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if !map.contains_key(name) {
                        wrong.push(format!("{}: is needed", below(at, name)));
                    }
                }
                let fields = s["properties"].as_object();
                for (name, v) in map {
                    if let Some(f) = fields.and_then(|f| f.get(name)) {
                        self.check_at(f, v, &below(at, name), wrong);
                    } else if s["additionalProperties"].is_object() {
                        self.check_at(&s["additionalProperties"], v, &below(at, name), wrong);
                    }
                }
                self.unknown(&self.fields(s), value, at, wrong);
            }
            _ => {}
        }
    }

    /// One of several forms has to fit; else the nearest says what is wrong.
    fn check_one_of(&self, one: &[Value], value: &Value, at: &str, wrong: &mut Vec<String>) {
        let mut nearest: Option<Vec<String>> = None;
        for form in one {
            let (f, _) = self.resolve(form);
            if f["type"] == "null" {
                if value.is_null() {
                    return;
                }
                continue;
            }
            let mut of = Vec::new();
            self.check_at(form, value, at, &mut of);
            if of.is_empty() {
                return;
            }
            // A form that says "not me" in a fixed word is further away.
            let far = |w: &[String]| {
                let other = w
                    .iter()
                    .any(|w| w.contains("has to be \"") || w.contains(" is not one of "));
                (other, w.len())
            };
            if nearest.as_ref().is_none_or(|n| far(&of) < far(n)) {
                nearest = Some(of);
            }
        }
        wrong.extend(nearest.unwrap_or_else(|| vec![format!("{at}: cannot be this")]));
    }

    /// Fields nobody knows are more likely mistyped than extra.
    fn unknown(&self, fields: &BTreeMap<String, Value>, value: &Value, at: &str, wrong: &mut Vec<String>) {
        if fields.is_empty() {
            return;
        }
        for name in value.as_object().into_iter().flatten().map(|(k, _)| k) {
            if !fields.contains_key(name) {
                wrong.push(format!("{}: {UNKNOWN}", below(at, name)));
            }
        }
    }

    /// What is wrong with the names and values of a query.
    pub fn check_query(op: &Operation, query: &Map<String, Value>) -> Vec<String> {
        let known: BTreeSet<&str> = op
            .params
            .iter()
            .filter(|p| !p.in_path)
            .map(|p| p.name.as_str())
            .collect();
        let mut wrong: Vec<String> = query
            .iter()
            .filter_map(|(k, v)| {
                if !known.contains(k.as_str()) {
                    let known: Vec<&str> = known.iter().copied().collect();
                    let known = if known.is_empty() {
                        "it takes none".to_owned()
                    } else {
                        format!("it takes {}", known.join(", "))
                    };
                    Some(format!("query {k}: {UNKNOWN}; {known}"))
                } else if v.is_object() || v.is_array() {
                    Some(format!("query {k}: has to be one value"))
                } else {
                    None
                }
            })
            .collect();
        for p in op.params.iter().filter(|p| !p.in_path && p.required) {
            if !query.contains_key(&p.name) {
                wrong.push(format!("query {}: is needed", p.name));
            }
        }
        wrong
    }
}

const UNKNOWN: &str = "there is no such field";

fn below(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_owned()
    } else {
        format!("{at}.{name}")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_path_is_what_the_router_makes_of_it() {
        let key = |m, p| SPEC.find(m, p).map(|o| o.key.as_str());
        assert_eq!(key("GET", "/hosts/12"), Some("GET /hosts/{id}"));
        assert_eq!(key("GET", "/hosts/retired"), Some("GET /hosts/retired"));
        assert_eq!(
            key("POST", "/hosts/{step1.id}/services"),
            Some("POST /hosts/{id}/services")
        );
        for p in [
            "hosts",
            "/hosts/",
            "/hosts//services",
            "/hosts/../users",
            "/hosts/1?x=1",
            "/hosts/1#x",
            "/hosts/1/../../users",
            "/nothing",
            "/hosts/{id}",
        ] {
            assert_eq!(key("GET", p), None, "{p}");
        }
    }

    #[test]
    fn every_name_means_one_thing() {
        // Two types with one name would overwrite each other in the document.
        // utoipa does not notice, so look at what the code declares.
        fn walk(dir: &std::path::Path, seen: &mut BTreeMap<String, Vec<String>>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, seen);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    let source = std::fs::read_to_string(&path).unwrap_or_default();
                    for (name, line) in declared(&source) {
                        seen.entry(name)
                            .or_default()
                            .push(format!("{}:{line}", path.display()));
                    }
                }
            }
        }
        fn declared(source: &str) -> Vec<(String, usize)> {
            let mut out = Vec::new();
            let (mut is_schema, mut called) = (false, None);
            for (i, line) in source.lines().enumerate() {
                let t = line.trim();
                if t.starts_with("#[derive")
                    || (is_schema && called.is_none() && t.starts_with("#[schema(as"))
                {
                    if t.contains("ToSchema") {
                        is_schema = true;
                    }
                    if let Some((_, rest)) = t.split_once("as = ") {
                        called = rest.split([')', ',']).next().map(str::to_owned);
                    }
                    continue;
                }
                let decl = t
                    .trim_start_matches("pub(crate) ")
                    .trim_start_matches("pub(super) ")
                    .trim_start_matches("pub ");
                if let Some(rest) = decl
                    .strip_prefix("struct ")
                    .or_else(|| decl.strip_prefix("enum "))
                {
                    if is_schema {
                        let own: String = rest
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_')
                            .collect();
                        out.push((called.take().unwrap_or(own), i + 1));
                    }
                    (is_schema, called) = (false, None);
                }
            }
            out
        }
        let mut seen = BTreeMap::new();
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for e in std::fs::read_dir(crates).into_iter().flatten().flatten() {
            walk(&e.path().join("src"), &mut seen);
        }
        assert!(seen.len() > 300, "{}", seen.len());
        let twice: Vec<_> = seen
            .iter()
            .filter(|(name, places)| places.len() > 1 && SPEC.schemas.contains_key(*name))
            .collect();
        assert!(
            twice.is_empty(),
            "give one of them #[schema(as = Name)]: {twice:#?}"
        );
    }

    #[test]
    fn bodies_are_checked() {
        let body = |key: &str| SPEC.operations[key].body.clone().unwrap_or_default();
        let host = body("PUT /hosts/{id}");
        assert_eq!(
            SPEC.check(
                &host,
                &json!({"name": "core-sw-01", "address": null, "check_target": null, "links": []})
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            SPEC.check(
                &host,
                &json!({"adress": "10.20.0.1", "check_port": -1, "addresses": [4]})
            ),
            [
                "name: is needed",
                "addresses[0]: has to be string",
                "check_port: has to be 0 or more",
                "adress: there is no such field"
            ]
        );
        let service = body("POST /hosts/{id}/services");
        assert_eq!(
            SPEC.check(
                &service,
                &json!({"name": "Ping", "kind": "icmp", "params": {"count": 3}})
            ),
            Vec::<String>::new()
        );
        assert!(
            SPEC.check(&service, &json!({"name": "Ping", "kind": "pong"}))[0]
                .starts_with("kind: \"pong\" is not one of")
        );
        assert!(SPEC.check(&service, &json!([]))[0].starts_with("the body: has to be object"));
        // What a step before makes fits everywhere.
        let folder = body("POST /hosts");
        assert!(
            SPEC.check(&folder, &json!({"name": "a", "folder_id": "{step1.id}"}))
                .is_empty()
        );
        assert!(
            !SPEC
                .check(&folder, &json!({"name": "a", "folder_id": "{step.id}"}))
                .is_empty()
        );
    }

    #[test]
    fn descriptions_are_readable() {
        for op in SPEC.operations.values() {
            let text = SPEC.describe(op);
            assert!(!op.summary.is_empty(), "{}", op.key);
            assert!(!text.contains("$ref"), "{}: {text}", op.key);
            assert!(text.len() < 40_000, "{}: {}", op.key, text.len());
        }
        let text = SPEC.describe(&SPEC.operations["POST /hosts/{id}/services"]);
        assert!(text.contains("  name: string  // Name (1 to 128"), "{text}");
        assert!(text.contains("  params?: object  // Probe settings"), "{text}");
    }

    #[test]
    fn references() {
        assert_eq!(reference("{step1.id}"), Some((1, "id")));
        assert_eq!(reference("{step12.host.id}"), Some((12, "host.id")));
        for t in [
            "{step0.id}",
            "{step1}",
            "{step1.}",
            "step1.id",
            "{step1.a b}",
            "{id}",
        ] {
            assert_eq!(reference(t), None, "{t}");
        }
    }
}
