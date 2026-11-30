use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use mfd_conformance::{BUNDLED_LEDGER, DIMENSIONS};
use serde_json::{Value, json};

#[test]
fn a_full_profile_still_requires_a_complete_inventory_in_a_mixed_gate() {
    let mut ledger: Value = serde_json::from_str(BUNDLED_LEDGER).expect("bundled ledger parses");
    assert_eq!(ledger["inventory_complete"], false);
    let capabilities = ledger["capabilities"].as_array_mut().expect("capabilities");
    let ids = [
        "interop.mfd-designs",
        "extensions.recursive-construction",
        "extensions.captured-services",
    ];
    capabilities.retain(|item| ids.iter().any(|id| item["id"] == *id));
    assert_eq!(capabilities.len(), ids.len());
    for capability in capabilities {
        capability["depends_on"] = json!([]);
        for dimension in DIMENSIONS {
            let support = &mut capability["support"];
            let assessment = if let Some(backend) = dimension.strip_prefix("vendor_backends.") {
                &mut support["vendor_backends"][backend]
            } else {
                &mut support[dimension]
            };
            *assessment = if dimension == "import" {
                json!({"status": "supported", "evidence": ["interop-docs"], "detail": "Synthetic gate control"})
            } else {
                json!({"status": "not_applicable", "evidence": ["vendor-manual"], "detail": "Synthetic gate control"})
            };
        }
    }

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "mfd-conformance-mixed-{}-{timestamp}.json",
        std::process::id()
    ));
    // Keep the same public evidence files, but change the fixture assessment for the gate.
    let gate = |ledger: &Value, dimensions: &[&str]| {
        std::fs::write(&path, ledger.to_string()).expect("write fixture");
        let output = Command::new(env!("CARGO_BIN_EXE_mfd-conformance"))
            .arg(&path)
            .args([
                "gate",
                "--capability",
                ids[0],
                "--capability",
                ids[1],
                "--format",
                "json",
            ])
            .args(dimensions)
            .output();
        std::fs::remove_file(&path).expect("remove fixture");
        let output = output.expect("run gate");
        assert!(output.stderr.is_empty(), "{:?}", output.stderr);
        (
            output.status.code(),
            serde_json::from_slice::<Value>(&output.stdout).expect("gate JSON"),
        )
    };

    let (status, report) = gate(&ledger, &[]);
    assert_eq!(report["summary"]["selection"]["full_profiles"], false);
    assert_eq!(report["in_scope_cells"], 2);
    assert_eq!(report["excluded_not_applicable_cells"], 30);
    assert_eq!(status, Some(1), "{report}");
    assert_eq!(report["passed"], false);
    assert_eq!(report["failures"].as_array().expect("failures").len(), 1);
    assert_eq!(report["failures"][0]["reason"], "incomplete_inventory");

    let (status, report) = gate(&ledger, &["--dimension", "import"]);
    assert_eq!(status, Some(0), "{report}");
    assert_eq!(report["passed"], true);

    ledger["inventory_complete"] = json!(true);
    let (status, report) = gate(&ledger, &[]);
    assert_eq!(status, Some(0), "{report}");
    assert_eq!(report["passed"], true);
}
