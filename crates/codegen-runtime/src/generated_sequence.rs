use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

use crate::{FunctionError, RuntimeError, Value};
use regex::{Regex, RegexBuilder};

pub const MAX_GENERATED_SEQUENCE_ITEMS: u128 = 1_000_000;
pub const MAX_RECURSIVE_SEQUENCE_DEPTH: usize = 256;
const MAX_TOKENIZE_REGEX_PATTERN_BYTES: usize = 64 * 1024;
const MAX_TOKENIZE_REGEX_COMPILED_BYTES: usize = 10 * 1024 * 1024;
const MAX_CACHED_TOKENIZE_REGEXES: usize = 256;
const MAX_CACHED_TOKENIZE_PATTERN_BYTES: usize = 256 * 1024;

struct CachedTokenizeRegexes {
    by_flags: [BTreeMap<Box<str>, Regex>; 16],
    count: usize,
    pattern_bytes: usize,
}

static TOKENIZE_REGEX_CACHE: RwLock<CachedTokenizeRegexes> = RwLock::new(CachedTokenizeRegexes {
    by_flags: [const { BTreeMap::new() }; 16],
    count: 0,
    pattern_bytes: 0,
});

#[derive(Clone, Copy)]
pub struct RecursiveCollectPaths<'a> {
    pub collection: &'a [&'a str],
    pub children: &'a [&'a str],
    pub descent_value: &'a [&'a str],
    pub values: &'a [&'a str],
    pub value: &'a [&'a str],
}

pub fn recursive_sequence_parameter(value: Value) -> Result<String, RuntimeError> {
    match value {
        Value::Null | Value::JsonNull(_) => Ok(String::new()),
        value => recursive_scalar_text(&value),
    }
}

pub fn recursive_collect(
    context: &crate::ScopeContext<'_>,
    paths: RecursiveCollectPaths<'_>,
    prefix: &str,
    separator: &str,
) -> Result<Vec<Value>, RuntimeError> {
    context.recursive_collect(paths, prefix, separator)
}

/// Collects from one exact owner's root collection in the receiving Basic
/// context. A same-owner frame pins its prefix, otherwise the endpoint root is
/// used; other owners and legacy frames never supply roots. Child, descent and
/// value paths, ordering and limits match [`recursive_collect`].
pub fn owned_recursive_collect(
    context: &crate::BasicScopeContext<'_>,
    owner: crate::SourceOwnerRef<'_>,
    paths: RecursiveCollectPaths<'_>,
    prefix: &str,
    separator: &str,
) -> Result<Vec<Value>, RuntimeError> {
    let roots = context.walk_owned_source(owner, paths.collection)?;
    let mut output = Vec::new();
    for root in &roots {
        crate::context::collect_recursive_root(
            root.terminal_instance(),
            paths,
            prefix,
            separator,
            &mut output,
        )?;
    }
    Ok(output)
}

pub(crate) fn recursive_scalar_text(value: &Value) -> Result<String, RuntimeError> {
    match value {
        Value::Bool(value) => Ok(value.to_string()),
        Value::Int(value) => Ok(value.to_string()),
        Value::Float(value) if value.is_finite() => Ok(value.to_string()),
        Value::String(value) => Ok(value.clone()),
        Value::Null
        | Value::JsonNull(_)
        | Value::XmlNil(_)
        | Value::Float(_)
        | Value::Decimal(_) => Err(FunctionError::TypeMismatch {
            function: "recursive-collect",
            got: value.type_name(),
        }
        .into()),
    }
}

/// Splits a string around one literal delimiter while preserving empty items.
pub fn tokenize(input: Value, delimiter: Value) -> Result<Vec<Value>, RuntimeError> {
    let input = sequence_string(input, "tokenize")?;
    let delimiter = sequence_string(delimiter, "tokenize")?;
    if delimiter.is_empty() {
        return Err(FunctionError::InvalidArgument {
            function: "tokenize",
            message: "requires a non-empty delimiter",
        }
        .into());
    }
    // Count borrowed fields before creating any owned output items.
    let requested = input.split(&delimiter).count() as u128;
    if requested > MAX_GENERATED_SEQUENCE_ITEMS {
        return Err(RuntimeError::GeneratedSequenceTooLarge {
            requested,
            max: MAX_GENERATED_SEQUENCE_ITEMS,
        });
    }

    Ok(input
        .split(&delimiter)
        .map(|value| Value::String(value.to_string()))
        .collect())
}

/// Chunks a string by Unicode scalar count, retaining a final short item.
pub fn tokenize_by_length(input: Value, length: Value) -> Result<Vec<Value>, RuntimeError> {
    let input = sequence_string(input, "tokenize-by-length")?;
    let length = match length {
        Value::Int(value) => Some(value),
        Value::Float(value) if value.is_finite() => Some(value.trunc() as i64),
        Value::String(value) => value.trim().parse().ok(),
        Value::Null
        | Value::JsonNull(_)
        | Value::XmlNil(_)
        | Value::Bool(_)
        | Value::Float(_)
        | Value::Decimal(_) => None,
    }
    .filter(|length| *length > 0)
    .ok_or(FunctionError::InvalidArgument {
        function: "tokenize-by-length",
        message: "requires a positive integer length",
    })?;
    // A wider positive length exceeds every addressable character buffer.
    // Saturating avoids wrapping to zero on narrower platforms.
    let length = usize::try_from(length).unwrap_or(usize::MAX);

    // Count before allocating character storage or any output items.
    let requested = (input.chars().count() as u128).div_ceil(length as u128);
    if requested > MAX_GENERATED_SEQUENCE_ITEMS {
        return Err(RuntimeError::GeneratedSequenceTooLarge {
            requested,
            max: MAX_GENERATED_SEQUENCE_ITEMS,
        });
    }

    let chars = input.chars().collect::<Vec<_>>();
    Ok(chars
        .chunks(length)
        .map(|chunk| Value::String(chunk.iter().collect()))
        .collect())
}

/// Splits text with the bounded XPath-compatible regular-expression flags.
pub fn tokenize_regex(
    input: Value,
    pattern: Value,
    flags: Option<Value>,
) -> Result<Vec<Value>, RuntimeError> {
    tokenize_regex_with_limit(input, pattern, flags, MAX_GENERATED_SEQUENCE_ITEMS as usize)
}

fn tokenize_regex_with_limit(
    input: Value,
    pattern: Value,
    flags: Option<Value>,
    max_items: usize,
) -> Result<Vec<Value>, RuntimeError> {
    let input = sequence_string(input, "tokenize-regexp")?;
    let pattern = sequence_string(pattern, "tokenize-regexp")?;
    let flags = flags
        .map(|value| sequence_string(value, "tokenize-regexp"))
        .transpose()?
        .unwrap_or_default();
    if pattern.len() > MAX_TOKENIZE_REGEX_PATTERN_BYTES {
        return Err(RuntimeError::TokenizeRegexPatternTooLarge {
            bytes: pattern.len(),
            max: MAX_TOKENIZE_REGEX_PATTERN_BYTES,
        });
    }

    let regex = compile_tokenize_regex(&pattern, &flags)?;
    if regex.is_match("")
        || regex
            .find_iter(&input)
            .any(|matched| matched.start() == matched.end())
    {
        return Err(RuntimeError::ZeroWidthTokenizeRegex);
    }
    if input.is_empty() {
        return Ok(Vec::new());
    }

    let values = regex
        .split(&input)
        .take(max_items.saturating_add(1))
        .map(|value| Value::String(value.to_string()))
        .collect::<Vec<_>>();
    if values.len() > max_items {
        return Err(RuntimeError::TokenizeRegexTooLarge {
            max: max_items as u128,
        });
    }
    Ok(values)
}

fn compile_tokenize_regex(pattern: &str, flags: &str) -> Result<Regex, RuntimeError> {
    let mut mask = 0usize;
    for flag in flags.chars() {
        match flag {
            'i' => mask |= 1,
            'm' => mask |= 2,
            's' => mask |= 4,
            'x' => mask |= 8,
            _ => {
                return Err(RuntimeError::InvalidTokenizeRegexFlags {
                    flags: flags.to_string(),
                });
            }
        }
    }
    if let Some(cached) = TOKENIZE_REGEX_CACHE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .by_flags[mask]
        .get(pattern)
    {
        return Ok(cached.clone());
    }
    // Compile outside the cache lock; invalid patterns are never retained.
    let mut builder = RegexBuilder::new(pattern);
    if mask & 1 != 0 {
        builder.case_insensitive(true);
    }
    if mask & 2 != 0 {
        builder.multi_line(true);
    }
    if mask & 4 != 0 {
        builder.dot_matches_new_line(true);
    }
    if mask & 8 != 0 {
        builder.ignore_whitespace(true);
    }
    let compiled = builder
        .size_limit(MAX_TOKENIZE_REGEX_COMPILED_BYTES)
        .dfa_size_limit(MAX_TOKENIZE_REGEX_COMPILED_BYTES)
        .build()
        .map_err(|error| RuntimeError::InvalidTokenizeRegex {
            message: error.to_string(),
        })?;
    if pattern.len() > MAX_CACHED_TOKENIZE_PATTERN_BYTES {
        return Ok(compiled);
    }
    let mut cache = TOKENIZE_REGEX_CACHE
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = cache.by_flags[mask].get(pattern) {
        return Ok(existing.clone());
    }
    if cache.count >= MAX_CACHED_TOKENIZE_REGEXES
        || cache.pattern_bytes + pattern.len() > MAX_CACHED_TOKENIZE_PATTERN_BYTES
    {
        for bucket in &mut cache.by_flags {
            bucket.clear();
        }
        cache.count = 0;
        cache.pattern_bytes = 0;
    }
    cache.count += 1;
    cache.pattern_bytes += pattern.len();
    cache.by_flags[mask].insert(pattern.into(), compiled.clone());
    Ok(compiled)
}

/// Generates an inclusive integer range with the engine's one-million-item
/// materialization bound. An absent lower bound defaults to one.
pub fn generate_sequence(from: Option<Value>, to: Value) -> Result<Vec<Value>, RuntimeError> {
    let from = from.map_or(Ok(1), sequence_integer)?;
    let to = sequence_integer(to)?;
    if from > to {
        return Ok(Vec::new());
    }
    let requested = (i128::from(to) - i128::from(from) + 1) as u128;
    if requested > MAX_GENERATED_SEQUENCE_ITEMS {
        return Err(RuntimeError::GeneratedSequenceTooLarge {
            requested,
            max: MAX_GENERATED_SEQUENCE_ITEMS,
        });
    }
    Ok((from..=to).map(Value::Int).collect())
}

fn sequence_string(value: Value, function: &'static str) -> Result<String, RuntimeError> {
    match value {
        Value::String(value) => Ok(value),
        value => Err(FunctionError::TypeMismatch {
            function,
            got: value.type_name(),
        }
        .into()),
    }
}

pub(crate) fn sequence_integer(value: Value) -> Result<i64, RuntimeError> {
    let coerced = match &value {
        Value::Int(value) => Some(*value),
        Value::Float(value) => exact_float_integer(*value),
        Value::String(value) => value.trim().parse::<i64>().ok().or_else(|| {
            value
                .trim()
                .parse::<f64>()
                .ok()
                .and_then(exact_float_integer)
        }),
        Value::Null
        | Value::JsonNull(_)
        | Value::XmlNil(_)
        | Value::Bool(_)
        | Value::Decimal(_) => None,
    };
    coerced.ok_or_else(|| {
        FunctionError::TypeMismatch {
            function: "generate-sequence",
            got: value.type_name(),
        }
        .into()
    })
}

fn exact_float_integer(value: f64) -> Option<i64> {
    (value.is_finite()
        && value.fract() == 0.0
        && value >= i64::MIN as f64
        && value < i64::MAX as f64)
        .then_some(value as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Instance, ScopeContext, field, group, repeated, scalar};
    use ir::XmlNil;

    #[test]
    fn literal_tokenize_preserves_empty_items_and_typed_failures() {
        assert_eq!(
            tokenize(Value::String("a,,b,".into()), Value::String(",".into())),
            Ok(vec![
                Value::String("a".into()),
                Value::String(String::new()),
                Value::String("b".into()),
                Value::String(String::new()),
            ])
        );
        assert_eq!(
            tokenize(Value::String(String::new()), Value::String("/".into())),
            Ok(vec![Value::String(String::new())])
        );
        assert!(matches!(
            tokenize(Value::Int(1), Value::String(",".into())),
            Err(RuntimeError::Function(FunctionError::TypeMismatch {
                function: "tokenize",
                got: "int"
            }))
        ));
        assert!(matches!(
            tokenize(Value::String("a".into()), Value::String(String::new())),
            Err(RuntimeError::Function(FunctionError::InvalidArgument {
                function: "tokenize",
                ..
            }))
        ));
    }

    #[test]
    fn length_tokenize_uses_unicode_scalars_and_engine_coercions() {
        assert_eq!(
            tokenize_by_length(Value::String("aé🙂z".into()), Value::Float(2.9)),
            Ok(vec![
                Value::String("aé".into()),
                Value::String("🙂z".into()),
            ])
        );
        assert_eq!(
            tokenize_by_length(Value::String(String::new()), Value::Int(2)),
            Ok(Vec::new())
        );
        assert!(matches!(
            tokenize_by_length(Value::String("abc".into()), Value::String("2.0".into())),
            Err(RuntimeError::Function(FunctionError::InvalidArgument {
                function: "tokenize-by-length",
                ..
            }))
        ));
    }

    #[test]
    fn regex_tokenize_is_bounded_and_preserves_typed_failures() {
        assert_eq!(
            tokenize_regex(
                Value::String("Alpha--beta---GAMMA".into()),
                Value::String("-+ BETA -+".into()),
                Some(Value::String("ix".into())),
            ),
            Ok(vec![
                Value::String("Alpha".into()),
                Value::String("GAMMA".into()),
            ])
        );
        assert_eq!(
            tokenize_regex(
                Value::String("--a--".into()),
                Value::String("-+".into()),
                None,
            ),
            Ok(vec![
                Value::String(String::new()),
                Value::String("a".into()),
                Value::String(String::new()),
            ])
        );
        assert_eq!(
            tokenize_regex(
                Value::String(String::new()),
                Value::String(",".into()),
                None,
            ),
            Ok(Vec::new())
        );
        assert!(matches!(
            tokenize_regex(Value::Int(1), Value::String(",".into()), None),
            Err(RuntimeError::Function(FunctionError::TypeMismatch {
                function: "tokenize-regexp",
                got: "int",
            }))
        ));
        assert!(matches!(
            tokenize_regex(
                Value::String("abc".into()),
                Value::String("a".into()),
                Some(Value::String("q".into())),
            ),
            Err(RuntimeError::InvalidTokenizeRegexFlags { .. })
        ));
        assert!(matches!(
            tokenize_regex(Value::String("abc".into()), Value::String("(".into()), None,),
            Err(RuntimeError::InvalidTokenizeRegex { .. })
        ));
        assert_eq!(
            tokenize_regex(
                Value::String("abc".into()),
                Value::String(r"\b".into()),
                None,
            ),
            Err(RuntimeError::ZeroWidthTokenizeRegex)
        );
        assert!(matches!(
            tokenize_regex(
                Value::String("abc".into()),
                Value::String("a".repeat(MAX_TOKENIZE_REGEX_PATTERN_BYTES + 1)),
                None,
            ),
            Err(RuntimeError::TokenizeRegexPatternTooLarge { .. })
        ));
        assert_eq!(
            tokenize_regex_with_limit(
                Value::String("a,b,c".into()),
                Value::String(",".into()),
                None,
                2,
            ),
            Err(RuntimeError::TokenizeRegexTooLarge { max: 2 })
        );
    }

    #[test]
    fn inclusive_ranges_default_descend_and_bound_without_overflow() {
        assert_eq!(
            generate_sequence(None, Value::Int(3)),
            Ok(vec![Value::Int(1), Value::Int(2), Value::Int(3)])
        );
        assert_eq!(
            generate_sequence(Some(Value::String("-2.0".into())), Value::Float(0.0)),
            Ok(vec![Value::Int(-2), Value::Int(-1), Value::Int(0)])
        );
        assert_eq!(
            generate_sequence(Some(Value::Int(3)), Value::Int(2)),
            Ok(Vec::new())
        );
        assert_eq!(
            generate_sequence(Some(Value::Int(i64::MIN)), Value::Int(i64::MAX)),
            Err(RuntimeError::GeneratedSequenceTooLarge {
                requested: 1_u128 << 64,
                max: MAX_GENERATED_SEQUENCE_ITEMS,
            })
        );
    }

    #[test]
    fn recursive_collect_is_preorder_and_preserves_parent_prefixes() {
        let directory =
            |name: &str, files: &[&str], children: Vec<Instance>| {
                group([
                    field("name", scalar(Value::String(name.into()))),
                    field(
                        "file",
                        repeated(files.iter().map(|file| {
                            group([field("name", scalar(Value::String((*file).into())))])
                        })),
                    ),
                    field("directory", repeated(children)),
                ])
            };
        let source = directory(
            "root",
            &["top.txt", "second.txt"],
            vec![directory("child", &["nested.txt"], Vec::new())],
        );
        let context = ScopeContext::new(&source);

        assert_eq!(
            recursive_collect(
                &context,
                RecursiveCollectPaths {
                    collection: &[],
                    children: &["directory"],
                    descent_value: &["name"],
                    values: &["file"],
                    value: &["name"],
                },
                "",
                "\\",
            ),
            Ok(vec![
                Value::String("\\root\\top.txt".into()),
                Value::String("\\root\\second.txt".into()),
                Value::String("\\root\\child\\nested.txt".into()),
            ])
        );
    }

    #[test]
    fn recursive_parameters_default_null_and_reject_non_scalars() {
        assert_eq!(recursive_sequence_parameter(Value::Null), Ok(String::new()));
        assert_eq!(
            recursive_sequence_parameter(Value::Bool(false)),
            Ok("false".into())
        );
        assert_eq!(
            recursive_sequence_parameter(Value::Float(12.5)),
            Ok("12.5".into())
        );
        assert!(matches!(
            recursive_sequence_parameter(Value::XmlNil(XmlNil)),
            Err(RuntimeError::Function(FunctionError::TypeMismatch {
                function: "recursive-collect",
                got: "xml nil"
            }))
        ));
    }

    #[test]
    fn recursive_collect_enforces_depth_before_pruning() {
        let mut source = group([
            field("name", scalar(Value::String("leaf".into()))),
            field("file", repeated(Vec::<Instance>::new())),
            field("directory", repeated(Vec::<Instance>::new())),
        ]);
        for depth in 0..MAX_RECURSIVE_SEQUENCE_DEPTH {
            source = group([
                field("name", scalar(Value::String(format!("level-{depth}")))),
                field("file", repeated(Vec::<Instance>::new())),
                field("directory", repeated([source])),
            ]);
        }
        let context = ScopeContext::new(&source);
        assert_eq!(
            recursive_collect(
                &context,
                RecursiveCollectPaths {
                    collection: &[],
                    children: &["directory"],
                    descent_value: &["name"],
                    values: &["file"],
                    value: &["name"],
                },
                "",
                "/",
            ),
            Err(RuntimeError::RecursiveSequenceDepth {
                limit: MAX_RECURSIVE_SEQUENCE_DEPTH,
            })
        );
    }

    fn length_tokenize_unicode_input(ascii: usize) -> Value {
        let mut text = String::with_capacity(ascii + '🙂'.len_utf8());
        for _ in 0..ascii {
            text.push('x');
        }
        text.push('🙂');
        Value::String(text)
    }

    #[test]
    fn length_tokenize_enforces_exact_generated_item_cap_before_materialization() {
        let maximum = MAX_GENERATED_SEQUENCE_ITEMS as usize;
        {
            // One million scalars, but more UTF-8 bytes and UTF-16 code units.
            // There is no second million-item expected vector.
            let original =
                tokenize_by_length(length_tokenize_unicode_input(maximum - 1), Value::Int(1));
            let values = match original {
                Ok(values) => values,
                Err(error) => panic!("exact-cap original refusal: {error:?}"),
            };
            eprintln!(
                "tokenize-by-length exact-cap original count={} last={:?}",
                values.len(),
                values.last()
            );
            assert_eq!(values.len(), maximum);
            assert!(
                values[..maximum - 1]
                    .iter()
                    .all(|value| matches!(value, Value::String(text) if text == "x"))
            );
            assert_eq!(values.last(), Some(&Value::String("🙂".into())));
        }
        // Drop the accepted million-item result before refusal cases. Fresh owned
        // inputs are only1–2MiB; each refusal must avoid the character/output arrays.
        for (ascii, length) in [
            (maximum, Value::Int(1)),
            (maximum * 2, Value::Int(2)),
            (maximum * 2, Value::Float(2.9)),
            (maximum * 2, Value::String(" \u{2003}+2\u{85} ".into())),
        ] {
            let original = tokenize_by_length(length_tokenize_unicode_input(ascii), length);
            let error = match original {
                Err(error) => error,
                Ok(values) => panic!(
                    "over-cap original unexpectedly returned {} items",
                    values.len()
                ),
            };
            eprintln!("tokenize-by-length over-cap original: {error:?}");
            assert_eq!(
                error,
                RuntimeError::GeneratedSequenceTooLarge {
                    requested: MAX_GENERATED_SEQUENCE_ITEMS + 1,
                    max: MAX_GENERATED_SEQUENCE_ITEMS,
                }
            );
            assert_eq!(
                error.to_string(),
                format!(
                    "generate-sequence requested {} items; maximum is {}",
                    MAX_GENERATED_SEQUENCE_ITEMS + 1,
                    MAX_GENERATED_SEQUENCE_ITEMS,
                )
            );
        }
    }

    #[test]
    fn length_tokenize_preserves_coercion_unicode_and_error_precedence() {
        let text = "e\u{301}🙂z!";
        for length in [
            Value::Int(2),
            Value::Float(2.9),
            Value::String(" \u{2003}+2\u{85} ".into()),
        ] {
            assert_eq!(
                tokenize_by_length(Value::String(text.into()), length).unwrap(),
                vec![
                    Value::String("e\u{301}".into()),
                    Value::String("🙂z".into()),
                    Value::String("!".into()),
                ]
            );
        }
        for length in [
            Value::Int(i64::MAX),
            Value::Float(f64::MAX),
            Value::String(i64::MAX.to_string()),
        ] {
            assert_eq!(
                tokenize_by_length(Value::String(text.into()), length).unwrap(),
                vec![Value::String(text.into())]
            );
        }
        assert!(
            tokenize_by_length(Value::String(String::new()), Value::Int(1))
                .unwrap()
                .is_empty()
        );
        for length in [
            Value::Int(0),
            Value::Int(-1),
            Value::Float(0.9),
            Value::Float(f64::NAN),
            Value::Float(f64::INFINITY),
            Value::String("2.0".into()),
            Value::Bool(true),
            Value::Null,
            Value::JsonNull(ir::JsonNull),
            Value::XmlNil(ir::XmlNil),
        ] {
            assert_eq!(
                tokenize_by_length(Value::String(String::new()), length),
                Err(RuntimeError::Function(FunctionError::InvalidArgument {
                    function: "tokenize-by-length",
                    message: "requires a positive integer length",
                }))
            );
        }
        assert_eq!(
            tokenize_by_length(Value::Bool(true), Value::Int(0)),
            Err(RuntimeError::Function(FunctionError::TypeMismatch {
                function: "tokenize-by-length",
                got: "bool",
            }))
        );
        assert_eq!(
            tokenize_by_length(
                length_tokenize_unicode_input(MAX_GENERATED_SEQUENCE_ITEMS as usize),
                Value::String("2.0".into())
            ),
            Err(RuntimeError::Function(FunctionError::InvalidArgument {
                function: "tokenize-by-length",
                message: "requires a positive integer length",
            })),
            "invalid width keeps precedence over the new cap"
        );
    }

    fn literal_tokenize_unicode_input(delimiters: usize) -> Value {
        let mut text = String::with_capacity(delimiters * "🙂|".len() + 3);
        for _ in 0..delimiters {
            text.push_str("🙂|");
        }
        text.push_str("end");
        Value::String(text)
    }

    #[test]
    fn literal_tokenize_enforces_exact_item_cap_before_output_materialization() {
        let maximum = MAX_GENERATED_SEQUENCE_ITEMS as usize;
        {
            // One accepted million-item result; no million-item expected collection.
            let original = tokenize(
                literal_tokenize_unicode_input(maximum - 1),
                Value::String("🙂|".into()),
            );
            let values = match original {
                Ok(values) => values,
                Err(error) => panic!("exact-cap original refusal: {error:?}"),
            };
            eprintln!(
                "tokenize exact-cap original count={} last={:?}",
                values.len(),
                values.last()
            );
            assert_eq!(values.len(), maximum);
            assert!(
                values[..maximum - 1]
                    .iter()
                    .all(|value| matches!(value, Value::String(text) if text.is_empty()))
            );
            assert_eq!(values.last(), Some(&Value::String("end".into())));
        }
        // Accepted output is dropped before fresh, bounded refusal inputs.
        for (input, delimiter, requested) in [
            (
                literal_tokenize_unicode_input(maximum),
                "🙂|",
                MAX_GENERATED_SEQUENCE_ITEMS + 1,
            ),
            (
                Value::String("x".repeat(maximum * 2)),
                "x",
                MAX_GENERATED_SEQUENCE_ITEMS * 2 + 1,
            ),
        ] {
            let original = tokenize(input, Value::String(delimiter.into()));
            let error = match original {
                Err(error) => error,
                Ok(values) => panic!(
                    "over-cap original unexpectedly returned {} items",
                    values.len()
                ),
            };
            eprintln!("tokenize over-cap original: {error:?}");
            assert_eq!(
                error,
                RuntimeError::GeneratedSequenceTooLarge {
                    requested,
                    max: MAX_GENERATED_SEQUENCE_ITEMS
                }
            );
            assert_eq!(
                error.to_string(),
                format!(
                    "generate-sequence requested {requested} items; maximum is {MAX_GENERATED_SEQUENCE_ITEMS}"
                )
            );
        }
    }

    #[test]
    fn literal_tokenize_preserves_unicode_empty_nonoverlap_and_error_order() {
        for (input, delimiter, expected) in [
            ("", ",", vec![""]),
            (",", ",", vec!["", ""]),
            ("a,,b,", ",", vec!["a", "", "b", ""]),
            ("🙂|a🙂|🙂|b🙂|", "🙂|", vec!["", "a", "", "b", ""]),
            ("ababa", "aba", vec!["", "ba"]),
            ("e\u{301}🙂", "e\u{301}", vec!["", "🙂"]),
            ("x", "🙂|longer", vec!["x"]),
        ] {
            assert_eq!(
                tokenize(Value::String(input.into()), Value::String(delimiter.into())).unwrap(),
                expected
                    .into_iter()
                    .map(|text| Value::String(text.into()))
                    .collect::<Vec<_>>()
            );
        }
        for input in [
            Value::String(String::new()),
            literal_tokenize_unicode_input(MAX_GENERATED_SEQUENCE_ITEMS as usize),
        ] {
            assert_eq!(
                tokenize(input, Value::String(String::new())),
                Err(RuntimeError::Function(FunctionError::InvalidArgument {
                    function: "tokenize",
                    message: "requires a non-empty delimiter",
                })),
                "invalid delimiter retains precedence over the item cap"
            );
        }
        assert_eq!(
            tokenize(Value::Int(1), Value::Bool(false)),
            Err(RuntimeError::Function(FunctionError::TypeMismatch {
                function: "tokenize",
                got: "int"
            })),
            "input type failure precedes delimiter type failure"
        );
        assert_eq!(
            tokenize(
                literal_tokenize_unicode_input(MAX_GENERATED_SEQUENCE_ITEMS as usize),
                Value::Bool(false)
            ),
            Err(RuntimeError::Function(FunctionError::TypeMismatch {
                function: "tokenize",
                got: "bool"
            })),
            "delimiter type failure precedes the cap"
        );
    }

    #[test]
    fn literal_tokenize_items_keep_parent_broadcast_and_raw_positions() {
        let source = group([field("Parent", scalar(Value::String("outer".into())))]);
        let parent = ScopeContext::new(&source);
        let values =
            tokenize(Value::String("🙂|a🙂|".into()), Value::String("🙂|".into())).unwrap();
        let items = crate::GeneratedItems::new(values);
        let contexts = parent.generated_items(&items);
        assert_eq!(contexts.len(), 3);
        for (index, (context, expected)) in contexts.iter().zip(["", "a", ""]).enumerate() {
            assert_eq!(
                context.resolve_scalar(&[]),
                Ok(Value::String(expected.into()))
            );
            assert_eq!(
                context.resolve_scalar(&["Parent"]),
                Ok(Value::String("outer".into()))
            );
            assert_eq!(context.position(&[]), index + 1);
        }
    }

    #[test]
    fn length_tokenize_platform_wide_positive_widths_keep_whole_unicode_chunk() {
        for width in [1_i64 << 32, (1_i64 << 32) + 1, i64::MAX] {
            // The final float rounds to 2^63 and retains the existing saturating
            // float-to-i64 coercion; it is not an exact i64::MAX representation.
            for length in [
                Value::Int(width),
                Value::String(format!(" \u{2003}+{width}\u{85} ")),
                Value::Float(width as f64),
            ] {
                for input in ["", "e\u{301}🙂z!"] {
                    let original = tokenize_by_length(Value::String(input.into()), length.clone());
                    eprintln!(
                        "platform-wide tokenize-by-length original width={length:?} input={input:?}: {original:?}"
                    );
                    let expected = if input.is_empty() {
                        Vec::new()
                    } else {
                        vec![Value::String(input.into())]
                    };
                    assert_eq!(original, Ok(expected));
                }
            }
        }
        for length in [
            Value::Int(0),
            Value::Int(-1),
            Value::Float(0.9),
            Value::Float(f64::NAN),
            Value::Float(f64::INFINITY),
            Value::String("4294967296.0".into()),
            Value::String("9223372036854775808".into()),
            Value::Bool(true),
        ] {
            let original = tokenize_by_length(Value::String("e\u{301}🙂z!".into()), length.clone());
            eprintln!(
                "platform-wide tokenize-by-length invalid original width={length:?}: {original:?}"
            );
            assert_eq!(
                original,
                Err(RuntimeError::Function(FunctionError::InvalidArgument {
                    function: "tokenize-by-length",
                    message: "requires a positive integer length",
                }))
            );
        }
        let original = tokenize_by_length(Value::Bool(true), Value::Int(1_i64 << 32));
        eprintln!("platform-wide tokenize-by-length input-type original: {original:?}");
        assert_eq!(
            original,
            Err(RuntimeError::Function(FunctionError::TypeMismatch {
                function: "tokenize-by-length",
                got: "bool",
            }))
        );
    }

    #[test]
    fn tokenize_regex_caches_compiled_patterns_within_bounds() {
        let first = tokenize_regex(
            Value::String("a,b;c".into()),
            Value::String("[,;]".into()),
            Some(Value::String("im".into())),
        )
        .unwrap();
        let second = tokenize_regex(
            Value::String("d;e,f".into()),
            Value::String("[,;]".into()),
            Some(Value::String("mi".into())),
        )
        .unwrap();
        assert_eq!(
            first,
            vec![
                Value::String("a".into()),
                Value::String("b".into()),
                Value::String("c".into()),
            ]
        );
        assert_eq!(
            second,
            vec![
                Value::String("d".into()),
                Value::String("e".into()),
                Value::String("f".into()),
            ]
        );
        // Invalid patterns and flags remain rejected on repeated calls.
        for _ in 0..2 {
            assert!(matches!(
                tokenize_regex(Value::String("a".into()), Value::String("[".into()), None),
                Err(RuntimeError::InvalidTokenizeRegex { .. })
            ));
            assert!(matches!(
                tokenize_regex(
                    Value::String("a".into()),
                    Value::String(",".into()),
                    Some(Value::String("q".into())),
                ),
                Err(RuntimeError::InvalidTokenizeRegexFlags { .. })
            ));
        }
        // Exceeding the cache entry cap resets cleanly without error.
        for index in 0..(MAX_CACHED_TOKENIZE_REGEXES + 16) {
            let delimiter = format!(r"\|{index}\|");
            let input = format!("left|{index}|right");
            let tokens =
                tokenize_regex(Value::String(input), Value::String(delimiter), None).unwrap();
            assert_eq!(
                tokens,
                vec![Value::String("left".into()), Value::String("right".into())]
            );
        }
        let cache = TOKENIZE_REGEX_CACHE
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        assert!(cache.count <= MAX_CACHED_TOKENIZE_REGEXES);
        assert!(cache.pattern_bytes <= MAX_CACHED_TOKENIZE_PATTERN_BYTES);
    }
}

#[cfg(test)]
#[path = "owned_recursive_collect_tests.rs"]
mod owned_recursive_collect_tests;
