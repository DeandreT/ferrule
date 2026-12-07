use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

use ir::Value;
use regex::{Regex, RegexBuilder};

use crate::{FunctionError, scalar::text as scalar_text};

const MAX_PATTERN_BYTES: usize = 64 * 1024;
const MAX_COMPILED_BYTES: usize = 10 * 1024 * 1024;
const MAX_REPLACEMENT_BYTES: usize = 64 * 1024;
const MAX_RESULT_BYTES: usize = 64 * 1024 * 1024;
const MAX_CACHED_REGEXES: usize = 256;
const MAX_CACHED_PATTERN_BYTES: usize = 256 * 1024;

struct CachedRegexes {
    by_flags: [BTreeMap<Box<str>, Regex>; 16],
    count: usize,
    pattern_bytes: usize,
}

static REGEX_CACHE: RwLock<CachedRegexes> = RwLock::new(CachedRegexes {
    by_flags: [const { BTreeMap::new() }; 16],
    count: 0,
    pattern_bytes: 0,
});

pub(super) fn matches(args: &[Value]) -> Result<Value, FunctionError> {
    let (input, pattern, flags) = match args {
        [input, pattern] => (input, pattern, String::new()),
        [input, pattern, flags] => (input, pattern, scalar_text(flags)),
        _ => {
            return Err(FunctionError::ArityMismatch {
                function: "matches",
                expected: 2,
                got: args.len(),
            });
        }
    };
    let input = scalar_text(input);
    let pattern = scalar_text(pattern);
    let regex = compile("matches", &pattern, &flags)?;
    Ok(Value::Bool(regex.is_match(&input)))
}

pub(super) fn match_pattern(args: &[Value]) -> Result<Value, FunctionError> {
    let [input, pattern] = args else {
        return Err(FunctionError::ArityMismatch {
            function: "match_pattern",
            expected: 2,
            got: args.len(),
        });
    };
    let input = scalar_text(input);
    let pattern = scalar_text(pattern);
    let regex = compile_anchored("match_pattern", &pattern)?;
    Ok(Value::Bool(regex.is_match(&input)))
}

pub(super) fn replace(args: &[Value]) -> Result<Value, FunctionError> {
    let (input, pattern, replacement, flags) = match args {
        [input, pattern, replacement] => (input, pattern, replacement, String::new()),
        [input, pattern, replacement, flags] => (input, pattern, replacement, scalar_text(flags)),
        _ => {
            return Err(FunctionError::ArityMismatch {
                function: "replace",
                expected: 3,
                got: args.len(),
            });
        }
    };
    let input = scalar_text(input);
    let pattern = scalar_text(pattern);
    let replacement = scalar_text(replacement);
    if replacement.len() > MAX_REPLACEMENT_BYTES {
        return Err(FunctionError::InvalidArgument {
            function: "replace",
            message: "replacement exceeds 64 KiB",
        });
    }
    let regex = compile("replace", &pattern, &flags)?;
    if regex.is_match("") {
        return Err(FunctionError::InvalidArgument {
            function: "replace",
            message: "pattern matches a zero-length string",
        });
    }
    let replacement = parse_replacement(&replacement, regex.captures_len() - 1)?;
    let mut output = String::new();
    let mut end = 0;
    for captures in regex.captures_iter(&input) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        if whole.start() == whole.end() {
            return Err(FunctionError::InvalidArgument {
                function: "replace",
                message: "pattern produced a zero-length match",
            });
        }
        push_bounded(&mut output, &input[end..whole.start()])?;
        for token in &replacement {
            match token {
                ReplacementToken::Literal(value) => push_bounded(&mut output, value)?,
                ReplacementToken::Group { index, suffix } => {
                    if let Some(value) = captures.get(*index) {
                        push_bounded(&mut output, value.as_str())?;
                    }
                    push_bounded(&mut output, suffix)?;
                }
            }
        }
        end = whole.end();
    }
    push_bounded(&mut output, &input[end..])?;
    Ok(Value::String(output))
}

fn compile(function: &'static str, pattern: &str, flags: &str) -> Result<Regex, FunctionError> {
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(FunctionError::InvalidArgument {
            function,
            message: "pattern exceeds 64 KiB",
        });
    }
    compile_bounded(function, pattern, flags)
}

fn compile_anchored(function: &'static str, pattern: &str) -> Result<Regex, FunctionError> {
    // Validate the caller's pattern alone first so unbalanced groups like
    // `a)(b` cannot become valid once wrapped in `\A(?:...)\z`.
    compile(function, pattern, "")?;
    let anchored = format!(r"\A(?:{pattern})\z");
    compile_bounded(function, &anchored, "").or_else(|_| {
        // An inline `(?x)` trailing `#` comment swallows `)\z` unless ended by LF.
        let terminated = format!("\\A(?:{pattern}\n)\\z");
        compile_bounded(function, &terminated, "")
    })
}

fn compile_bounded(
    function: &'static str,
    pattern: &str,
    flags: &str,
) -> Result<Regex, FunctionError> {
    let mut mask = 0usize;
    for flag in flags.chars() {
        match flag {
            'i' => mask |= 1,
            'm' => mask |= 2,
            's' => mask |= 4,
            'x' => mask |= 8,
            _ => {
                return Err(FunctionError::InvalidArgument {
                    function,
                    message: "flags contain an unsupported value",
                });
            }
        }
    }
    if let Some(cached) = REGEX_CACHE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .by_flags[mask]
        .get(pattern)
    {
        return Ok(cached.clone());
    }
    // Compile outside the cache lock; invalid patterns are never retained.
    let mut builder = RegexBuilder::new(pattern);
    builder.size_limit(MAX_COMPILED_BYTES);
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
        .build()
        .map_err(|_| FunctionError::InvalidArgument {
            function,
            message: "pattern is invalid or exceeds the compiled-size limit",
        })?;
    if pattern.len() > MAX_CACHED_PATTERN_BYTES {
        return Ok(compiled);
    }
    let mut cache = REGEX_CACHE.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = cache.by_flags[mask].get(pattern) {
        return Ok(existing.clone());
    }
    if cache.count >= MAX_CACHED_REGEXES
        || cache.pattern_bytes + pattern.len() > MAX_CACHED_PATTERN_BYTES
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

#[derive(Debug, PartialEq, Eq)]
enum ReplacementToken {
    Literal(String),
    Group { index: usize, suffix: String },
}

fn parse_replacement(
    replacement: &str,
    group_count: usize,
) -> Result<Vec<ReplacementToken>, FunctionError> {
    let mut tokens = Vec::new();
    let mut literal = String::new();
    let mut chars = replacement.char_indices().peekable();
    while let Some((_, character)) = chars.next() {
        match character {
            '\\' => match chars.next() {
                Some((_, escaped @ ('\\' | '$'))) => literal.push(escaped),
                _ => return invalid_replacement(),
            },
            '$' => {
                let Some(&(start, digit)) = chars.peek() else {
                    return invalid_replacement();
                };
                if !digit.is_ascii_digit() {
                    return invalid_replacement();
                }
                if !literal.is_empty() {
                    tokens.push(ReplacementToken::Literal(std::mem::take(&mut literal)));
                }
                chars.next();
                let mut end = start + digit.len_utf8();
                while let Some(&(index, next)) = chars.peek()
                    && next.is_ascii_digit()
                {
                    chars.next();
                    end = index + next.len_utf8();
                }
                let digits = &replacement[start..end];
                let (index, suffix) = resolve_group(digits, group_count);
                tokens.push(ReplacementToken::Group { index, suffix });
            }
            other => literal.push(other),
        }
    }
    if !literal.is_empty() {
        tokens.push(ReplacementToken::Literal(literal));
    }
    Ok(tokens)
}

fn resolve_group(digits: &str, group_count: usize) -> (usize, String) {
    let mut prefix_end = digits.len();
    loop {
        if let Ok(index) = digits[..prefix_end].parse::<usize>()
            && (index <= group_count || index <= 9)
        {
            return (index, digits[prefix_end..].to_string());
        }
        prefix_end -= 1;
    }
}

fn invalid_replacement<T>() -> Result<T, FunctionError> {
    Err(FunctionError::InvalidArgument {
        function: "replace",
        message: "replacement has an invalid dollar or backslash escape",
    })
}

fn push_bounded(output: &mut String, value: &str) -> Result<(), FunctionError> {
    let next = output
        .len()
        .checked_add(value.len())
        .filter(|size| *size <= MAX_RESULT_BYTES)
        .ok_or(FunctionError::InvalidArgument {
            function: "replace",
            message: "result exceeds 64 MiB",
        })?;
    output.reserve(next - output.len());
    output.push_str(value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_coerces_scalars_and_rejects_bad_regex_inputs() {
        assert_eq!(
            matches(&[Value::Int(120), Value::String(r"2\d".into())]),
            Ok(Value::Bool(true))
        );
        for args in [
            vec![Value::String("value".into()), Value::String("[".into())],
            vec![
                Value::String("value".into()),
                Value::String("value".into()),
                Value::String("q".into()),
            ],
            vec![
                Value::String("value".into()),
                Value::String("a".repeat(MAX_PATTERN_BYTES + 1)),
            ],
        ] {
            assert!(matches!(
                matches(&args),
                Err(FunctionError::InvalidArgument {
                    function: "matches",
                    ..
                })
            ));
        }
    }

    #[test]
    fn replace_supports_xpath_groups_flags_and_escapes() {
        assert_eq!(
            replace(&[
                Value::String("abracadabra".into()),
                Value::String("a(.)".into()),
                Value::String("a$1$1".into()),
            ]),
            Ok(Value::String("abbraccaddabbra".into()))
        );
        assert_eq!(
            replace(&[
                Value::String("Ferrule 2026".into()),
                Value::String(r"(ferrule)\s+(\d+)".into()),
                Value::String(r"$2:\$1=\\$1".into()),
                Value::String("i".into()),
            ]),
            Ok(Value::String(r"2026:$1=\Ferrule".into()))
        );
        assert_eq!(
            replace(&[
                Value::String("ab".into()),
                Value::String("(a)".into()),
                Value::String("$10-$23-$9-$0".into()),
            ]),
            Ok(Value::String("a0-3--ab".into()))
        );
    }

    #[test]
    fn replace_rejects_zero_width_invalid_replacement_and_bounds() {
        for args in [
            vec![
                Value::String("abc".into()),
                Value::String("a*".into()),
                Value::String("x".into()),
            ],
            vec![
                Value::String("abc".into()),
                Value::String("a".into()),
                Value::String("$x".into()),
            ],
            vec![
                Value::String("abc".into()),
                Value::String("a".into()),
                Value::String("x".repeat(MAX_REPLACEMENT_BYTES + 1)),
            ],
        ] {
            assert!(matches!(
                replace(&args),
                Err(FunctionError::InvalidArgument {
                    function: "replace",
                    ..
                })
            ));
        }
    }

    #[test]
    fn regex_cache_reuses_canonical_flags_respects_bounds_and_isolates_threads() {
        let pattern = r"^-?[1-9][0-9]{2}\.[0-9]{2}$";
        let first = compile("matches", pattern, "im").unwrap();
        let second = compile("matches", pattern, "mi").unwrap();
        assert_eq!(first.as_str(), second.as_str());
        assert_eq!(
            matches(&[
                Value::String("123.45".into()),
                Value::String(pattern.into()),
            ]),
            Ok(Value::Bool(true))
        );
        assert_eq!(
            matches(&[
                Value::String("012.34".into()),
                Value::String(pattern.into()),
            ]),
            Ok(Value::Bool(false))
        );
        // Invalid patterns and unsupported flags are never retained.
        for _ in 0..2 {
            assert!(compile("matches", "[", "").is_err());
            assert!(compile("matches", "abc", "q").is_err());
        }
        // Concurrent calls with mixed flags preserve behavior and stay bounded.
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|worker| {
                    scope.spawn(move || {
                        for iter in 0..32 {
                            let input = if iter % 2 == 0 { "ABC" } else { "abc" };
                            let sensitive = matches(&[
                                Value::String(input.into()),
                                Value::String("^abc$".into()),
                            ])
                            .unwrap();
                            assert_eq!(sensitive, Value::Bool(iter % 2 != 0));
                            let insensitive = matches(&[
                                Value::String(input.into()),
                                Value::String("^abc$".into()),
                                Value::String(if worker % 2 == 0 { "im" } else { "mi" }.into()),
                            ])
                            .unwrap();
                            assert_eq!(insensitive, Value::Bool(true));
                        }
                    })
                })
                .collect();
            for handle in handles {
                handle.join().unwrap();
            }
        });
        // Filling past MAX_CACHED_REGEXES resets cleanly and keeps bounds.
        for index in 0..(MAX_CACHED_REGEXES + 16) {
            let pat = format!("^item-{index}$");
            assert_eq!(
                matches(&[Value::String(format!("item-{index}")), Value::String(pat),]),
                Ok(Value::Bool(true))
            );
        }
        let cache = REGEX_CACHE.read().unwrap_or_else(PoisonError::into_inner);
        assert!(cache.count <= MAX_CACHED_REGEXES);
        assert!(cache.pattern_bytes <= MAX_CACHED_PATTERN_BYTES);
    }

    #[test]
    fn match_pattern_anchors_whole_text_and_handles_edge_cases() {
        let cases = [
            (Value::String("123456".into()), r"[0-9]{1,6}", true),
            (Value::String("1234567".into()), r"[0-9]{1,6}", false),
            (Value::String("x123".into()), r"[0-9]+", false),
            (Value::String("123x".into()), r"[0-9]+", false),
            (Value::String("123\n".into()), r"[0-9]+", false),
            (Value::String("\n123".into()), r"[0-9]+", false),
            (Value::String("abc\ndef".into()), r"(?m)^abc$", false),
            (Value::String("abc\ndef".into()), r".*", false),
            (Value::String("abc\ndef".into()), r"(?s).*", true),
            (
                Value::String("abc*def".into()),
                r"[\s\S]*[\*~\r\n][\s\S]*",
                true,
            ),
            (
                Value::String("abc\ndef".into()),
                r"[\s\S]*[\*~\r\n][\s\S]*",
                true,
            ),
            (
                Value::String("abcdef".into()),
                r"[\s\S]*[\*~\r\n][\s\S]*",
                false,
            ),
            (Value::String("123456".into()), r"\A[0-9]{1,6}\z", true),
            (Value::String("1234567".into()), r"\A[0-9]{1,6}\z", false),
            (Value::String("foo".into()), r"foo|bar", true),
            (Value::String("bar".into()), r"foo|bar", true),
            (Value::String("foox".into()), r"foo|bar", false),
            (Value::String("xbar".into()), r"foo|bar", false),
            (Value::String("ab".into()), r"a|ab", true),
            (Value::String("abc".into()), r"a|ab", false),
            (Value::String("a.b".into()), r"a\.b", true),
            (Value::String("axb".into()), r"a\.b", false),
            (Value::String("ABC".into()), r"(?i)abc", true),
            (
                Value::String("ab".into()),
                r"(?x) a b # trailing comment",
                true,
            ),
            (
                Value::String("ab\n".into()),
                r"(?x) a b # trailing comment",
                false,
            ),
            (Value::String("🙂".into()), r".", true),
            (Value::String(String::new()), "", true),
            (Value::String("a".into()), "", false),
            (Value::Null, "", true),
            (Value::Null, ".*", true),
            (Value::Null, "a+", false),
            (Value::Int(12345), r"\d{5}", true),
            (Value::Int(12345), r"\d{3}", false),
            (Value::Bool(true), "true", true),
        ];
        for (input, pattern, expected) in cases {
            assert_eq!(
                match_pattern(&[input.clone(), Value::String(pattern.into())]),
                Ok(Value::Bool(expected)),
                "input={input:?} pattern={pattern:?}"
            );
        }
        // Exact 64 KiB pattern is accepted even after adding `\A(?:...)\z`.
        let max_pattern = "a".repeat(MAX_PATTERN_BYTES);
        assert_eq!(
            match_pattern(&[
                Value::String(max_pattern.clone()),
                Value::String(max_pattern),
            ]),
            Ok(Value::Bool(true))
        );
    }

    #[test]
    fn match_pattern_rejects_invalid_patterns_and_wrong_arity() {
        for pattern in [
            "[".to_string(),
            ")".to_string(),
            "(abc".to_string(),
            // Unbalanced parentheses must never become valid once wrapped in `\A(?:...)\z`.
            "foo)(bar".to_string(),
            "a".repeat(MAX_PATTERN_BYTES + 1),
        ] {
            assert!(
                matches!(
                    match_pattern(&[
                        Value::String("foobar".into()),
                        Value::String(pattern.clone())
                    ]),
                    Err(FunctionError::InvalidArgument {
                        function: "match_pattern",
                        ..
                    })
                ),
                "expected invalid pattern error for {pattern:?}"
            );
        }
        for args in [
            vec![],
            vec![Value::String("abc".into())],
            vec![
                Value::String("abc".into()),
                Value::String("abc".into()),
                Value::String("i".into()),
            ],
        ] {
            assert_eq!(
                match_pattern(&args),
                Err(FunctionError::ArityMismatch {
                    function: "match_pattern",
                    expected: 2,
                    got: args.len(),
                })
            );
        }
    }
}
