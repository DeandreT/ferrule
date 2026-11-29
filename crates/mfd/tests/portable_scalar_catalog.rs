use std::collections::{BTreeMap, BTreeSet};

use ir::Value;

const CASES: &str = include_str!("../../../conformance/scalars/portable-dispatch.tsv");

#[test]
fn portable_scalar_dispatch_covers_native_catalog_and_smoke_inputs() {
    // FlexText requires a parser layout and is lowered to its own expression.
    assert!(functions::builtin("flextext_parse_field").is_some());
    assert_eq!(
        codegen::ScalarFunction::from_name("flextext_parse_field"),
        None
    );
    let mut expected = BTreeMap::new();
    for definition in functions::builtin_catalog() {
        let name = definition.native_name;
        if name == "flextext_parse_field" {
            continue;
        }
        let function = codegen::ScalarFunction::from_name(name)
            .unwrap_or_else(|| panic!("no portable scalar dispatch for {name}"));
        assert_eq!(function.as_str(), name);
        assert!(expected.insert(name, definition.arity).is_none(), "{name}");
    }
    let portable: BTreeSet<_> = codegen::SUPPORTED_SCALAR_CALLS
        .iter()
        .map(|function| function.as_str())
        .collect();
    assert_eq!(portable.len(), codegen::SUPPORTED_SCALAR_CALLS.len());
    assert_eq!(portable, expected.keys().copied().collect());

    let mut rows = CASES.lines();
    assert_eq!(
        rows.next(),
        Some("name\tminimum\tmaximum\tstep\targuments\tresult")
    );
    let mut observed = Vec::new();
    for line in rows {
        let columns: Vec<_> = line.split('\t').collect();
        let [name, minimum, maximum, step, arguments, result] = columns.as_slice() else {
            panic!("invalid dispatch case: {line}");
        };
        let name = *name;
        observed.push(name);
        let arity = expected[name];
        let maximum = match *maximum {
            "*" => None,
            count => Some(count.parse::<usize>().unwrap()),
        };
        assert_eq!(minimum.parse::<usize>().unwrap(), arity.minimum(), "{name}");
        assert_eq!(maximum, arity.maximum(), "{name}");
        assert_eq!(
            step.parse::<usize>().unwrap(),
            arity.step().unwrap_or(1),
            "{name}"
        );

        // Each range reaches its upper bound; variadics exercise at least one
        // repeated group. C# calls every accepted prefix of these arguments.
        let args: Vec<Value> = serde_json::from_str(arguments).unwrap();
        assert!(arity.accepts(args.len()), "{name}");
        if let Some(maximum) = maximum {
            assert_eq!(args.len(), maximum, "{name}");
        } else {
            assert!(
                args.len() >= arity.minimum() + arity.step().unwrap(),
                "{name}"
            );
        }
        let actual = functions::call(name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
        match (name, *result) {
            ("create_guid", "guid") => assert!(matches!(actual, Value::String(ref s)
                if s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))),
            ("random", "random") => {
                assert!(matches!(actual, Value::Float(x) if (0.0..1.0).contains(&x)))
            }
            _ => assert_eq!(
                actual,
                serde_json::from_str::<Value>(result).unwrap(),
                "{name}"
            ),
        }
    }
    assert_eq!(observed, expected.keys().copied().collect::<Vec<_>>());
}

#[test]
fn csharp_dispatch_exposes_exactly_the_portable_names() {
    // Call has no enumeration API. Check its literal arms for extra names;
    // the C# smoke test independently invokes the compiled method.
    let source = include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.cs");
    let (_, switch) = source.split_once("return function switch").unwrap();
    let (arms, _) = switch.split_once("_ => throw").unwrap();
    let mut names = BTreeSet::new();
    let mut literals = arms.split('"').skip(1);
    while let Some(name) = literals.next() {
        let suffix = literals
            .next()
            .expect("unterminated C# literal")
            .trim_start();
        if suffix.starts_with("=>") || suffix.starts_with("or ") {
            assert!(names.insert(name), "duplicate C# dispatch name: {name}");
        }
    }
    let portable: BTreeSet<_> = codegen::SUPPORTED_SCALAR_CALLS
        .iter()
        .map(|function| function.as_str())
        .collect();
    assert_eq!(names, portable);
}
