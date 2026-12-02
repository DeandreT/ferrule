use std::error::Error;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;
use test_support::TempDir;

/// An ordinary three-level nested JSON target imports through the CLI.
#[test]
fn strict_import_of_a_nested_json_target_completes() -> Result<(), Box<dyn Error>> {
    let fixtures =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nested-json-stack");
    let dir = TempDir::new("nested-json-stack")?;
    for file in ["nested.mfd", "source.schema.json", "report.schema.json"] {
        std::fs::copy(fixtures.join(file), dir.join(file))?;
    }
    let out = dir.join("project.json");
    let result = Command::new(env!("CARGO_BIN_EXE_ferrule"))
        .current_dir(dir.path())
        .args(["import-mfd", "--require-executable", "--mfd"])
        .arg(dir.join("nested.mfd"))
        .arg("--out")
        .arg(&out)
        .output()?;
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    let project: Value = serde_json::from_slice(&std::fs::read(&out)?)?;
    assert!(project.is_object());
    Ok(())
}
