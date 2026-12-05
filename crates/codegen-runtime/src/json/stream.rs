//! Single-pass UTF-8 JSON reader and writer for simple prepared schemas.
//!
//! Avoids building an intermediate `serde_json::Value` DOM when the schema has
//! no complex JSON Schema assertions. Any syntax edge case, shape violation,
//! constraint mismatch, or output size overflow returns `Err(Fallback)` so the
//! caller seamlessly falls back to the general `format_json` path, preserving
//! exact error types, messages, and precedence.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Write as _;

use ir::{Instance, ScalarType, ScalarTypeSet, SchemaKind, SchemaNode, Value};

use super::{JsonOutputFormat, MAX_JSON_DOCUMENT_BYTES};

/// Matches `serde_json`'s default recursion limit (128 nested containers).
const MAX_PARSED_DEPTH: usize = 127;

/// Inline slot stack threshold for object reading (avoids a `Vec` allocation
/// for every small/medium JSON object).
const INLINE_OBJECT_SLOTS: usize = 24;

/// Signals that the fast streaming path could not complete and the caller must
/// run the general `format_json` path to preserve exact behavior and errors.
pub(super) struct Fallback;

#[derive(Clone, Copy)]
struct NullLayers {
    whole: bool,
    single: bool,
    value: bool,
}

pub(super) struct FastJsonPlan {
    root: FastNode,
}

struct FastNode {
    name: String,
    /// Pre-escaped JSON property prefix (`"name": ` or `"name":`) is avoided so
    /// one plan serves both Pretty and Compact; `escaped_name` stores the exact
    /// JSON string bytes `"..."` for zero-scan key writing.
    escaped_name: Box<[u8]>,
    repeating: bool,
    null: NullLayers,
    kind: FastKind,
}

enum FastKind {
    Scalar(ScalarType),
    ScalarUnion(ScalarTypeSet),
    Group(FastGroup),
}

struct FastGroup {
    children: Box<[FastNode]>,
    required_indices: Box<[usize]>,
    /// Lookup map built only when `children.len() > 16`; smaller groups scan
    /// linearly over the contiguous slice.
    child_index: Option<HashMap<String, usize>>,
}

impl FastGroup {
    fn find_child(&self, name: &str) -> Option<usize> {
        if let Some(map) = &self.child_index {
            map.get(name).copied()
        } else {
            self.children.iter().position(|child| child.name == name)
        }
    }
}

impl FastNode {
    fn is_scalar(&self) -> bool {
        matches!(self.kind, FastKind::Scalar(_) | FastKind::ScalarUnion(_))
    }

    fn missing_instance(&self) -> Instance {
        if self.null.whole {
            return Instance::Scalar(Value::Null);
        }
        if self.repeating {
            return Instance::Repeated(Vec::new());
        }
        match self.kind {
            FastKind::Scalar(_) | FastKind::ScalarUnion(_) => Instance::Scalar(Value::Null),
            FastKind::Group(_) => Instance::Group(Vec::new().into()),
        }
    }

    fn is_boundary_absence(&self, instance: &Instance) -> bool {
        if let Instance::MappedSequence(items) = instance
            && items.is_empty()
            && !self.repeating
        {
            return true;
        }
        matches!(instance, Instance::Scalar(Value::Null))
            && (self.null.whole || (!self.repeating && self.is_scalar()))
    }
}

impl FastJsonPlan {
    /// Compiles a fast plan if every node in `schema` uses only features
    /// handled directly by the streaming reader and writer.
    pub(super) fn compile(schema: &SchemaNode) -> Option<Self> {
        Some(Self {
            root: compile_node(schema)?,
        })
    }

    /// Parses `text` directly into an [`Instance`] tree without an intermediate
    /// `serde_json::Value` DOM.
    pub(super) fn parse(&self, text: &str) -> Result<Instance, Fallback> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut reader = JsonReader {
            text,
            bytes: text.as_bytes(),
            pos: 0,
        };
        reader.skip_ws();
        let instance = if self.root.repeating {
            reader.read_repeated(&self.root, 0)?
        } else if matches!(self.root.kind, FastKind::Group(_)) && reader.peek() == Some(b'[') {
            reader.read_array_items(&self.root, 0)?
        } else {
            reader.read_single(&self.root, 0)?
        };
        reader.skip_ws();
        if reader.pos != reader.bytes.len() {
            return Err(Fallback);
        }
        Ok(instance)
    }

    /// Serializes `instance` directly to UTF-8 JSON bytes in a single pass.
    pub(super) fn serialize(
        &self,
        instance: &Instance,
        format: JsonOutputFormat,
    ) -> Result<Vec<u8>, Fallback> {
        let mut writer = JsonWriter {
            buf: Vec::with_capacity(4096),
            pretty: matches!(format, JsonOutputFormat::Pretty),
        };
        match instance {
            Instance::Repeated(items) if !self.root.repeating => {
                writer.write_array_items(&self.root, items, 0)?;
            }
            _ => writer.write_node(&self.root, instance, 0)?,
        }
        if writer.pretty {
            writer.push_byte(b'\n')?;
        }
        Ok(writer.buf)
    }
}

/// Returns `true` if `schema` or any descendant declares `json_allowed_values`
/// or `json_multiple_of` constraints validated by `codegen-runtime::json`.
pub(super) fn schema_has_boundary_constraints(schema: &SchemaNode) -> bool {
    if schema.json_allowed_values.is_some() || schema.json_multiple_of.is_some() {
        return true;
    }
    if let SchemaKind::Group {
        children, dynamic, ..
    } = &schema.kind
    {
        if children.iter().any(schema_has_boundary_constraints) {
            return true;
        }
        if let Some(dynamic) = dynamic
            && schema_has_boundary_constraints(dynamic)
        {
            return true;
        }
    }
    false
}

fn compile_node(schema: &SchemaNode) -> Option<FastNode> {
    if schema.recursive_ref.is_some()
        || schema.json_array_wrapper_item().is_some()
        || schema.json_any
        || schema.json_tuple.is_some()
        || schema.fixed.is_some()
        || schema.json_allowed_values.is_some()
        || schema.numeric_range.is_some()
        || schema.json_multiple_of.is_some()
        || schema.string_length_range.is_some()
        || schema.json_patterns.is_some()
        || schema.item_count_range.is_some()
        || schema.json_contains.is_some()
        || schema.json_unique_items
        || schema.property_count_range.is_some()
        || schema.json_property_dependencies.is_some()
        || schema.json_dependent_schemas.is_some()
        || schema.json_property_names.is_some()
        || schema.json_pattern_property_names.is_some()
    {
        return None;
    }

    let is_scalar = matches!(
        schema.kind,
        SchemaKind::Scalar { .. } | SchemaKind::ScalarUnion { .. }
    );
    if (schema.nullable && !is_scalar)
        || (schema.container_nullable && is_scalar && !schema.repeating)
        || (schema.json_object_item_nullable.is_some() && (is_scalar || !schema.repeating))
    {
        return None;
    }

    let null = if !schema.repeating {
        if is_scalar {
            NullLayers {
                whole: false,
                single: false,
                value: schema.nullable,
            }
        } else {
            NullLayers {
                whole: schema.container_nullable,
                single: schema.container_nullable,
                value: false,
            }
        }
    } else {
        let item_null = if is_scalar {
            schema.nullable
        } else {
            schema
                .json_object_item_nullable
                .unwrap_or(schema.container_nullable)
        };
        NullLayers {
            whole: schema.container_nullable,
            single: !is_scalar && item_null,
            value: is_scalar && item_null,
        }
    };

    let kind = match &schema.kind {
        SchemaKind::Scalar { ty } => FastKind::Scalar(*ty),
        SchemaKind::ScalarUnion { types } => FastKind::ScalarUnion(*types),
        SchemaKind::Group {
            children,
            alternatives,
            required,
            dynamic,
            ..
        } => {
            if !alternatives.is_empty() || dynamic.is_some() {
                return None;
            }
            let mut seen = HashSet::with_capacity(children.len());
            let mut compiled_children = Vec::with_capacity(children.len());
            for child in children {
                if !seen.insert(child.name.as_str()) {
                    return None;
                }
                compiled_children.push(compile_node(child)?);
            }
            let mut required_indices = Vec::with_capacity(required.len());
            for req in required {
                let idx = compiled_children.iter().position(|c| c.name == *req)?;
                required_indices.push(idx);
            }
            let child_index = if compiled_children.len() > 16 {
                let mut map = HashMap::with_capacity(compiled_children.len());
                for (index, child) in compiled_children.iter().enumerate() {
                    map.insert(child.name.clone(), index);
                }
                Some(map)
            } else {
                None
            };
            FastKind::Group(FastGroup {
                children: compiled_children.into_boxed_slice(),
                required_indices: required_indices.into_boxed_slice(),
                child_index,
            })
        }
    };

    let mut escaped_name = Vec::with_capacity(schema.name.len() + 2);
    append_json_string_unchecked(&mut escaped_name, &schema.name);

    Some(FastNode {
        name: schema.name.clone(),
        escaped_name: escaped_name.into_boxed_slice(),
        repeating: schema.repeating,
        null,
        kind,
    })
}

struct JsonReader<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonReader<'a> {
    #[inline]
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    #[inline]
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn consume_literal(&mut self, lit: &[u8]) -> Result<(), Fallback> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(Fallback)
        }
    }

    fn read_node(&mut self, node: &FastNode, depth: usize) -> Result<Instance, Fallback> {
        if node.repeating {
            self.read_repeated(node, depth)
        } else {
            self.read_single(node, depth)
        }
    }

    fn read_repeated(&mut self, node: &FastNode, depth: usize) -> Result<Instance, Fallback> {
        self.skip_ws();
        if self.peek() == Some(b'n') && node.null.whole {
            self.consume_literal(b"null")?;
            return Ok(Instance::Scalar(Value::json_null()));
        }
        self.read_array_items(node, depth)
    }

    fn read_array_items(&mut self, node: &FastNode, depth: usize) -> Result<Instance, Fallback> {
        let next_depth = depth + 1;
        if next_depth > MAX_PARSED_DEPTH {
            return Err(Fallback);
        }
        if self.peek() != Some(b'[') {
            return Err(Fallback);
        }
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Instance::Repeated(Vec::new()));
        }
        let mut items = Vec::new();
        loop {
            items.push(self.read_single(node, next_depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Instance::Repeated(items));
                }
                _ => return Err(Fallback),
            }
        }
    }

    fn read_single(&mut self, node: &FastNode, depth: usize) -> Result<Instance, Fallback> {
        self.skip_ws();
        if self.peek() == Some(b'n') && node.null.single {
            self.consume_literal(b"null")?;
            return Ok(Instance::Scalar(Value::json_null()));
        }
        match &node.kind {
            FastKind::Scalar(ty) => self.read_scalar(*ty, node.null.value).map(Instance::Scalar),
            FastKind::ScalarUnion(types) => self
                .read_scalar_union(*types, node.null.value)
                .map(Instance::Scalar),
            FastKind::Group(group) => self.read_object(group, depth),
        }
    }

    fn read_object(&mut self, group: &FastGroup, depth: usize) -> Result<Instance, Fallback> {
        let next_depth = depth + 1;
        if next_depth > MAX_PARSED_DEPTH {
            return Err(Fallback);
        }
        if self.peek() != Some(b'{') {
            return Err(Fallback);
        }
        self.pos += 1;
        self.skip_ws();

        let count = group.children.len();
        if count <= INLINE_OBJECT_SLOTS {
            let mut inline_slots: [Option<Instance>; INLINE_OBJECT_SLOTS] =
                [const { None }; INLINE_OBJECT_SLOTS];
            self.fill_object_slots(group, &mut inline_slots[..count], next_depth)?;
            return Ok(build_group_from_slots(group, &mut inline_slots[..count]));
        }

        let mut heap_slots = vec![None; count];
        self.fill_object_slots(group, &mut heap_slots, next_depth)?;
        Ok(build_group_from_slots(group, &mut heap_slots))
    }

    fn fill_object_slots(
        &mut self,
        group: &FastGroup,
        slots: &mut [Option<Instance>],
        depth: usize,
    ) -> Result<(), Fallback> {
        if self.peek() == Some(b'}') {
            self.pos += 1;
        } else {
            loop {
                let key = self.read_str_cow()?;
                let child_idx = group.find_child(&key).ok_or(Fallback)?;
                self.skip_ws();
                if self.peek() != Some(b':') {
                    return Err(Fallback);
                }
                self.pos += 1;
                let value = self.read_node(&group.children[child_idx], depth)?;
                slots[child_idx] = Some(value);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => {
                        self.pos += 1;
                        self.skip_ws();
                    }
                    Some(b'}') => {
                        self.pos += 1;
                        break;
                    }
                    _ => return Err(Fallback),
                }
            }
        }
        for &req in &group.required_indices {
            if slots[req].is_none() {
                return Err(Fallback);
            }
        }
        Ok(())
    }

    fn read_scalar(&mut self, ty: ScalarType, nullable: bool) -> Result<Value, Fallback> {
        if self.peek() == Some(b'n') && nullable {
            self.consume_literal(b"null")?;
            return Ok(Value::json_null());
        }
        match ty {
            ScalarType::String => self.read_string_owned().map(Value::String),
            ScalarType::Bool => self.read_bool().map(Value::Bool),
            ScalarType::Int => self.read_i64().map(Value::Int),
            ScalarType::Float => self.read_f64().map(Value::Float),
        }
    }

    fn read_scalar_union(
        &mut self,
        types: ScalarTypeSet,
        nullable: bool,
    ) -> Result<Value, Fallback> {
        match self.peek() {
            Some(b'n') if nullable => {
                self.consume_literal(b"null")?;
                Ok(Value::json_null())
            }
            Some(b'"') if types.contains(ScalarType::String) => {
                self.read_string_owned().map(Value::String)
            }
            Some(b't' | b'f') if types.contains(ScalarType::Bool) => {
                self.read_bool().map(Value::Bool)
            }
            Some(b'-' | b'0'..=b'9') => {
                let (slice, is_float) = self.scan_number()?;
                if !is_float
                    && types.contains(ScalarType::Int)
                    && let Ok(int) = slice.parse::<i64>()
                {
                    return Ok(Value::Int(int));
                }
                if types.contains(ScalarType::Float) {
                    return parse_exact_json_f64(slice, is_float).map(Value::Float);
                }
                Err(Fallback)
            }
            _ => Err(Fallback),
        }
    }

    fn read_bool(&mut self) -> Result<bool, Fallback> {
        match self.peek() {
            Some(b't') => {
                self.consume_literal(b"true")?;
                Ok(true)
            }
            Some(b'f') => {
                self.consume_literal(b"false")?;
                Ok(false)
            }
            _ => Err(Fallback),
        }
    }

    fn read_str_cow(&mut self) -> Result<Cow<'a, str>, Fallback> {
        if self.peek() != Some(b'"') {
            return Err(Fallback);
        }
        self.pos += 1;
        let start = self.pos;
        let bytes = self.bytes;
        let mut i = start;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' {
                self.pos = i + 1;
                return Ok(Cow::Borrowed(&self.text[start..i]));
            }
            if b == b'\\' {
                return self.read_escaped_string(start, i).map(Cow::Owned);
            }
            if b < 0x20 {
                return Err(Fallback);
            }
            i += 1;
        }
        Err(Fallback)
    }

    fn read_string_owned(&mut self) -> Result<String, Fallback> {
        match self.read_str_cow()? {
            Cow::Borrowed(s) => Ok(s.to_owned()),
            Cow::Owned(s) => Ok(s),
        }
    }

    fn read_escaped_string(
        &mut self,
        start: usize,
        first_escape: usize,
    ) -> Result<String, Fallback> {
        let mut out = String::with_capacity(first_escape - start + 16);
        out.push_str(&self.text[start..first_escape]);
        let bytes = self.bytes;
        let mut i = first_escape;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' {
                self.pos = i + 1;
                return Ok(out);
            }
            if b == b'\\' {
                i += 1;
                let esc = *bytes.get(i).ok_or(Fallback)?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    // Defer \uXXXX (including surrogate pairs) to serde_json.
                    _ => return Err(Fallback),
                }
                i += 1;
                let seg_start = i;
                while i < bytes.len() {
                    let next = bytes[i];
                    if next == b'"' || next == b'\\' {
                        break;
                    }
                    if next < 0x20 {
                        return Err(Fallback);
                    }
                    i += 1;
                }
                if i > seg_start {
                    out.push_str(&self.text[seg_start..i]);
                }
                continue;
            }
            if b < 0x20 {
                return Err(Fallback);
            }
            i += 1;
        }
        Err(Fallback)
    }

    fn read_i64(&mut self) -> Result<i64, Fallback> {
        let (slice, is_float) = self.scan_number()?;
        if is_float {
            return Err(Fallback);
        }
        slice.parse::<i64>().map_err(|_| Fallback)
    }

    fn read_f64(&mut self) -> Result<f64, Fallback> {
        let (slice, is_float) = self.scan_number()?;
        parse_exact_json_f64(slice, is_float)
    }

    /// Scans one RFC 8259 number token and returns `(lexeme, has_fraction_or_exponent)`.
    fn scan_number(&mut self) -> Result<(&'a str, bool), Fallback> {
        let bytes = self.bytes;
        let start = self.pos;
        let mut i = start;
        let negative = bytes.get(i) == Some(&b'-');
        if negative {
            i += 1;
        }
        match bytes.get(i) {
            Some(b'0') => {
                i += 1;
                // Leading zero followed by digit is invalid JSON.
                if bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    return Err(Fallback);
                }
            }
            Some(b'1'..=b'9') => {
                i += 1;
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
            }
            _ => return Err(Fallback),
        }
        let mut is_float = false;
        if bytes.get(i) == Some(&b'.') {
            is_float = true;
            i += 1;
            if !bytes.get(i).is_some_and(u8::is_ascii_digit) {
                return Err(Fallback);
            }
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        if matches!(bytes.get(i), Some(b'e' | b'E')) {
            is_float = true;
            i += 1;
            if matches!(bytes.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            if !bytes.get(i).is_some_and(u8::is_ascii_digit) {
                return Err(Fallback);
            }
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        let slice = &self.text[start..i];
        // Defer `-0` to serde_json to keep exact signed-zero handling.
        if !is_float && slice == "-0" {
            return Err(Fallback);
        }
        self.pos = i;
        Ok((slice, is_float))
    }
}

fn parse_exact_json_f64(slice: &str, is_float: bool) -> Result<f64, Fallback> {
    if !is_float {
        if let Ok(int) = slice.parse::<i64>() {
            return ir::i64_to_exact_f64(int).ok_or(Fallback);
        }
        // Large positive integers > i64::MAX fall back for exact u64 check.
        return Err(Fallback);
    }
    let parsed = slice.parse::<f64>().map_err(|_| Fallback)?;
    if !parsed.is_finite() {
        return Err(Fallback);
    }
    Ok(parsed)
}

fn build_group_from_slots(group: &FastGroup, slots: &mut [Option<Instance>]) -> Instance {
    let mut out = Vec::with_capacity(group.children.len());
    for (index, child) in group.children.iter().enumerate() {
        let value = slots[index]
            .take()
            .unwrap_or_else(|| child.missing_instance());
        out.push((child.name.clone(), value));
    }
    Instance::Group(out.into())
}

struct JsonWriter {
    buf: Vec<u8>,
    pretty: bool,
}

impl JsonWriter {
    #[inline]
    fn check_limit(&self, additional: usize) -> Result<(), Fallback> {
        if self
            .buf
            .len()
            .checked_add(additional)
            .is_none_or(|n| n > MAX_JSON_DOCUMENT_BYTES)
        {
            return Err(Fallback);
        }
        Ok(())
    }

    #[inline]
    fn push_byte(&mut self, byte: u8) -> Result<(), Fallback> {
        self.check_limit(1)?;
        self.buf.push(byte);
        Ok(())
    }

    #[inline]
    fn push_bytes(&mut self, bytes: &[u8]) -> Result<(), Fallback> {
        self.check_limit(bytes.len())?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    fn write_indent(&mut self, depth: usize) -> Result<(), Fallback> {
        const SPACES: &[u8; 64] =
            b"                                                                ";
        let mut remaining = depth * 2;
        self.check_limit(remaining)?;
        while remaining > 0 {
            let chunk = remaining.min(SPACES.len());
            self.buf.extend_from_slice(&SPACES[..chunk]);
            remaining -= chunk;
        }
        Ok(())
    }

    fn write_node(
        &mut self,
        node: &FastNode,
        instance: &Instance,
        depth: usize,
    ) -> Result<(), Fallback> {
        if matches!(instance, Instance::Scalar(Value::JsonNull(_))) && node.null.whole {
            return self.push_bytes(b"null");
        }
        if node.repeating {
            let items = match instance {
                Instance::Repeated(items) | Instance::MappedSequence(items) => items,
                _ => return Err(Fallback),
            };
            return self.write_array_items(node, items, depth);
        }
        self.write_single(node, instance, depth)
    }

    fn write_array_items(
        &mut self,
        node: &FastNode,
        items: &[Instance],
        depth: usize,
    ) -> Result<(), Fallback> {
        if items.is_empty() {
            return self.push_bytes(b"[]");
        }
        self.push_byte(b'[')?;
        let item_depth = depth + 1;
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.push_byte(b',')?;
            }
            if self.pretty {
                self.push_byte(b'\n')?;
                self.write_indent(item_depth)?;
            }
            self.write_single(node, item, item_depth)?;
        }
        if self.pretty {
            self.push_byte(b'\n')?;
            self.write_indent(depth)?;
        }
        self.push_byte(b']')
    }

    fn write_single(
        &mut self,
        node: &FastNode,
        instance: &Instance,
        depth: usize,
    ) -> Result<(), Fallback> {
        let instance = match instance {
            Instance::MappedSequence(items) => match items.as_slice() {
                [item] => item,
                _ => return Err(Fallback),
            },
            item => item,
        };
        if matches!(instance, Instance::Scalar(Value::JsonNull(_))) && node.null.single {
            return self.push_bytes(b"null");
        }
        match (&node.kind, instance) {
            (FastKind::Scalar(ty), Instance::Scalar(value)) => {
                self.write_scalar(*ty, node.null.value, value)
            }
            (FastKind::ScalarUnion(types), Instance::Scalar(value)) => {
                self.write_scalar_union(*types, node.null.value, value)
            }
            (FastKind::Group(group), Instance::Group(fields)) => {
                self.write_object(group, fields, depth)
            }
            _ => Err(Fallback),
        }
    }

    fn write_object(
        &mut self,
        group: &FastGroup,
        fields: &[(String, Instance)],
        depth: usize,
    ) -> Result<(), Fallback> {
        let child_depth = depth + 1;
        let mut wrote_any = false;
        // Since compiled group children have unique names, if fields[0..k]
        // match children[0..k] then fields[k] is guaranteed to be the first
        // occurrence of children[k].name.
        let mut aligned = fields.len() == group.children.len();
        self.push_byte(b'{')?;
        for (child_idx, child) in group.children.iter().enumerate() {
            let matched = if aligned && fields[child_idx].0 == child.name {
                Some(&fields[child_idx].1)
            } else {
                aligned = false;
                fields
                    .iter()
                    .find(|(name, _)| name == &child.name)
                    .map(|(_, val)| val)
            };
            let Some(value) = matched else {
                if group.required_indices.contains(&child_idx) {
                    return Err(Fallback);
                }
                continue;
            };
            if child.is_boundary_absence(value) {
                if group.required_indices.contains(&child_idx) {
                    return Err(Fallback);
                }
                continue;
            }
            if wrote_any {
                self.push_byte(b',')?;
            } else {
                wrote_any = true;
            }
            if self.pretty {
                self.push_byte(b'\n')?;
                self.write_indent(child_depth)?;
            }
            self.push_bytes(&child.escaped_name)?;
            if self.pretty {
                self.push_bytes(b": ")?;
            } else {
                self.push_byte(b':')?;
            }
            self.write_node(child, value, child_depth)?;
        }
        if wrote_any && self.pretty {
            self.push_byte(b'\n')?;
            self.write_indent(depth)?;
        }
        self.push_byte(b'}')
    }

    fn write_scalar(
        &mut self,
        ty: ScalarType,
        nullable: bool,
        value: &Value,
    ) -> Result<(), Fallback> {
        match (ty, value) {
            (_, Value::JsonNull(_)) if nullable => self.push_bytes(b"null"),
            (ScalarType::String, Value::String(text)) => self.write_json_string(text),
            (ScalarType::String, Value::Bool(b)) => {
                self.push_bytes(if *b { b"\"true\"" } else { b"\"false\"" })
            }
            (ScalarType::String, Value::Int(i)) => {
                self.push_byte(b'"')?;
                self.write_i64(*i)?;
                self.push_byte(b'"')
            }
            (ScalarType::Int, Value::Int(i)) => self.write_i64(*i),
            (ScalarType::Int, Value::String(s)) => {
                let parsed = ir::parse_exact_decimal_i64(s).ok_or(Fallback)?;
                self.write_i64(parsed)
            }
            (ScalarType::Float, Value::Int(i)) if ir::i64_to_exact_f64(*i).is_some() => {
                self.write_i64(*i)
            }
            (ScalarType::Float, Value::Float(f)) if f.is_finite() => self.write_f64(*f),
            (ScalarType::Bool, Value::Bool(b)) => {
                self.push_bytes(if *b { b"true" } else { b"false" })
            }
            _ => Err(Fallback),
        }
    }

    fn write_scalar_union(
        &mut self,
        types: ScalarTypeSet,
        nullable: bool,
        value: &Value,
    ) -> Result<(), Fallback> {
        match value {
            Value::JsonNull(_) if nullable => self.push_bytes(b"null"),
            Value::String(s) if types.contains(ScalarType::String) => self.write_json_string(s),
            Value::Int(i) if types.contains(ScalarType::Int) => self.write_i64(*i),
            Value::Int(i)
                if types.contains(ScalarType::Float) && ir::i64_to_exact_f64(*i).is_some() =>
            {
                self.write_i64(*i)
            }
            Value::Float(f) if types.contains(ScalarType::Float) && f.is_finite() => {
                self.write_f64(*f)
            }
            Value::Bool(b) if types.contains(ScalarType::Bool) => {
                self.push_bytes(if *b { b"true" } else { b"false" })
            }
            _ => Err(Fallback),
        }
    }

    fn write_i64(&mut self, value: i64) -> Result<(), Fallback> {
        let mut stack = [0u8; 24];
        let mut cursor = stack.len();
        let negative = value < 0;
        let mut mag = value.unsigned_abs();
        loop {
            cursor -= 1;
            stack[cursor] = b'0' + (mag % 10) as u8;
            mag /= 10;
            if mag == 0 {
                break;
            }
        }
        if negative {
            cursor -= 1;
            stack[cursor] = b'-';
        }
        self.push_bytes(&stack[cursor..])
    }

    fn write_f64(&mut self, value: f64) -> Result<(), Fallback> {
        let mut scratch = [0u8; 32];
        let mut slice = &mut scratch[..];
        let before = slice.len();
        serde_json::to_writer(&mut slice, &value).map_err(|_| Fallback)?;
        let written = before - slice.len();
        self.push_bytes(&scratch[..written])
    }

    fn write_json_string(&mut self, text: &str) -> Result<(), Fallback> {
        // Reserve worst-case check lazily; fast path checks exact length + 2.
        let bytes = text.as_bytes();
        self.check_limit(bytes.len() + 2)?;
        self.buf.push(b'"');
        let mut start = 0;
        for (i, &b) in bytes.iter().enumerate() {
            if b >= 0x20 && b != b'"' && b != b'\\' {
                continue;
            }
            if i > start {
                self.buf.extend_from_slice(&bytes[start..i]);
            }
            let escaped: &[u8] = match b {
                b'"' => b"\\\"",
                b'\\' => b"\\\\",
                0x08 => b"\\b",
                0x0C => b"\\f",
                b'\n' => b"\\n",
                b'\r' => b"\\r",
                b'\t' => b"\\t",
                control => {
                    let mut hex = [b'\\', b'u', b'0', b'0', 0, 0];
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    hex[4] = HEX[(control >> 4) as usize];
                    hex[5] = HEX[(control & 0x0F) as usize];
                    self.push_bytes(&hex)?;
                    start = i + 1;
                    continue;
                }
            };
            self.push_bytes(escaped)?;
            start = i + 1;
        }
        if start < bytes.len() {
            self.push_bytes(&bytes[start..])?;
        }
        self.push_byte(b'"')
    }
}

fn append_json_string_unchecked(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    let bytes = text.as_bytes();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if b >= 0x20 && b != b'"' && b != b'\\' {
            continue;
        }
        if i > start {
            out.extend_from_slice(&bytes[start..i]);
        }
        match b {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            control => {
                let _ = write!(out, "\\u{control:04x}");
            }
        }
        start = i + 1;
    }
    if start < bytes.len() {
        out.extend_from_slice(&bytes[start..]);
    }
    out.push(b'"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::PreparedJsonSchema;

    fn sample_schema() -> SchemaNode {
        let union_types = ScalarTypeSet::new([ScalarType::String, ScalarType::Int])
            .expect("distinct union scalar types");
        SchemaNode::group(
            "Order",
            vec![
                SchemaNode::scalar("id", ScalarType::String),
                SchemaNode::scalar("count", ScalarType::Int),
                SchemaNode::scalar("amount", ScalarType::Float),
                SchemaNode::scalar("active", ScalarType::Bool),
                SchemaNode::scalar("note", ScalarType::String)
                    .nullable()
                    .expect("scalar nullable"),
                SchemaNode::scalar_union("tag", union_types),
                SchemaNode::group(
                    "lines",
                    vec![
                        SchemaNode::scalar("sku", ScalarType::String),
                        SchemaNode::scalar("qty", ScalarType::Int),
                    ],
                )
                .repeating(),
            ],
        )
        .with_required_fields(vec!["id".into()])
        .expect("valid required")
    }

    #[test]
    fn fast_plan_matches_legacy_parse_and_serialize_across_edge_cases() {
        let schema = sample_schema();
        let encoded = serde_json::to_string(&schema).expect("schema serializes");
        let prepared = PreparedJsonSchema::prepare(&encoded).expect("schema prepares");
        assert!(
            FastJsonPlan::compile(&schema).is_some(),
            "sample schema compiles to fast plan"
        );

        let docs = [
            r#"{"id":"A-1","count":42,"amount":12.5,"active":true,"note":null,"tag":7,"lines":[{"sku":"X\"1\n\t\\","qty":3},{"sku":"café","qty":-5}]}"#,
            // Duplicate keys (valid overwrite + invalid-first fallback)
            r#"{"id":"A-2","count":1,"count":9,"amount":0,"active":false,"tag":"ok","lines":[]}"#,
            r#"{"id":"A-3","count":"bad","count":9,"amount":1.25,"active":true,"tag":"ok","lines":[]}"#,
            // Unicode escape + BOM + signed zero + integer exact float
            "\u{feff}{\"id\":\"\\u0041\",\"count\":0,\"amount\":-0,\"active\":false,\"note\":\"hi\",\"tag\":-9223372036854775808,\"lines\":[]}",
            // Missing optional fields
            r#"{"id":"A-4"}"#,
        ];

        for doc in docs {
            let expected = format_json::from_str(doc, &schema).expect("legacy parse succeeds");
            let actual = prepared.parse_json(doc).expect("prepared parse succeeds");
            assert_eq!(actual, expected, "parse mismatch for {doc}");

            let expected_pretty = format_json::to_string(&schema, &actual).expect("legacy pretty");
            let actual_pretty = prepared.serialize_json(&actual).expect("prepared pretty");
            assert_eq!(actual_pretty, expected_pretty, "pretty mismatch for {doc}");

            let expected_val = format_json::to_value(&schema, &actual).expect("legacy value");
            let expected_compact = serde_json::to_string(&expected_val).expect("legacy compact");
            let actual_compact = prepared
                .serialize_json_compact(&actual)
                .expect("prepared compact");
            assert_eq!(
                actual_compact, expected_compact,
                "compact mismatch for {doc}"
            );
        }

        // Invalid documents fall back cleanly with identical errors.
        for bad in [
            r#"{"count":1}"#,                          // missing required id
            r#"{"id":"A","extra":1}"#,                 // undeclared property
            r#"{"id":"A","amount":9007199254740993}"#, // int outside exact f64
            r#"{"id":"A","count":1} trailing"#,        // trailing garbage
            r#"{"id":"A","count":01}"#,                // leading zero
            r#"{"id":"A","count":1,"amount":1e400}"#,  // non-finite float
        ] {
            let legacy_err = format_json::from_str(bad, &schema).unwrap_err().to_string();
            let err = prepared.parse_json(bad).unwrap_err();
            assert!(
                matches!(err, crate::JsonBoundaryError::InvalidInput { ref message } if *message == legacy_err),
                "expected exact error for {bad}: got {err:?}, want {legacy_err}"
            );
        }
    }
}
