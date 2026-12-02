use std::error::Error;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;
use test_support::TempDir;

#[test]
fn strict_terminal_item_connection_refusals_preserve_the_destination() -> Result<(), Box<dyn Error>>
{
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../mfd/tests/fixtures/json-variable-current-item");
    let design = std::fs::read_to_string(fixtures.join("mapping.mfd"))?;
    let dir = TempDir::new("terminal-item-cli")?;
    for schema in [
        "source.schema.json",
        "view.schema.json",
        "report.schema.json",
    ] {
        std::fs::copy(fixtures.join(schema), dir.join(schema))?;
    }
    let sentinel = b"original destination\n";
    let existing = dir.write("existing.json", sentinel)?;
    let modified = std::fs::metadata(&existing)?.modified()?;
    let absent = dir.join("absent/project.json");
    for (variant, reason) in [
        (
            design.replace("</graph>", "</graph><graph><vertices/></graph>"),
            "terminal item requires exactly one canonical connection container",
        ),
        (
            design
                .replace(
                    "<graph><vertices>",
                    r#"<graph><edges><edge edgekey="90"><data><dataconnection type="99"/></data></edge></edges><vertices>"#,
                )
                .replace(r#"<edge vertexkey="20"/>"#, r#"<edge vertexkey="20" edgekey="90"/>"#),
            "terminal item proof wire has unsupported or ambiguous connection metadata",
        ),
        (
            design.replace(r#"inpkey="7" outkey="8""#, r#"inpkey="7" outkey="13""#),
            "terminal item connections require one saved output pin and one saved input pin",
        ),
        (
            design.replace("<graph><vertices>", r#"<graph><vertices note="1">"#),
            "terminal item has a noncanonical saved connection declaration",
        ),
    ] {
        assert_ne!(variant, design);
        let mapping = dir.write("mapping.mfd", variant)?;
        for destination in [&absent, &existing] {
            let result = Command::new(env!("CARGO_BIN_EXE_ferrule"))
                .current_dir(dir.path())
                .args(["--diagnostics", "json", "import-mfd", "--require-executable", "--mfd"])
                .arg(&mapping)
                .arg("--out")
                .arg(destination)
                .output()?;
            assert_eq!(result.status.code(), Some(1), "{result:?}");
            assert!(result.stdout.is_empty(), "{result:?}");
            let stderr = std::str::from_utf8(&result.stderr)?;
            let diagnostics: Vec<Value> = stderr.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
            assert!(diagnostics.iter().any(|entry| {
                entry["command"] == "import-mfd"
                    && entry["severity"] == "error"
                    && entry["message"].as_str().is_some_and(|message| message.contains(reason))
            }), "{stderr}");
            assert!(!absent.parent().unwrap().exists());
            assert_eq!(std::fs::read(&existing)?, sentinel);
            assert_eq!(std::fs::metadata(&existing)?.modified()?, modified);
        }
    }
    Ok(())
}
