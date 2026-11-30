//! The standalone .NET runtime ships source and doesn't require Rust to build.
//! Regenerate just its string adapters with `FERRULE_UPDATE_SCALAR_DISPATCH=1
//! cargo test -p codegen-csharp --test scalar_dispatch`.
use std::{fmt::Write as _, fs, path::Path};

use codegen::ScalarFunction;

#[test]
fn runtime_string_adapters_match_the_catalog() {
    const MARKER: &str =
        "            // Generated from the portable scalar catalog (scalar_dispatch test).\n";
    const FALLBACK: &str = "            _ =>";
    let runtime =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/csharp/Ferrule.Runtime");
    for (filename, scoped) in [("FerruleFunctions.cs", false), ("ScopeContext.cs", true)] {
        let path = runtime.join(filename);
        let original = fs::read_to_string(&path).unwrap();
        let source = original.replace("\r\n", "\n");
        let (before, switch) = source.split_once(MARKER).expect("scalar dispatch marker");
        let (actual, after) = switch.split_once(FALLBACK).expect("dynamic fallback");
        let mut expected = String::new();
        for function in ScalarFunction::ALL {
            if !scoped || function.uses_json_projection() {
                let name = function.as_str();
                let method = function.csharp_method();
                let arguments = if scoped {
                    "source, arguments"
                } else {
                    "arguments"
                };
                writeln!(expected, "            \"{name}\" => {method}({arguments}),").unwrap();
            }
        }
        if expected != actual
            && std::env::var("FERRULE_UPDATE_SCALAR_DISPATCH").as_deref() == Ok("1")
        {
            let mut updated = format!("{before}{MARKER}{expected}{FALLBACK}{after}");
            if original.contains("\r\n") {
                updated = updated.replace('\n', "\r\n");
            }
            fs::write(path, updated).unwrap();
        } else {
            assert_eq!(expected, actual, "{filename}");
        }
    }
}
