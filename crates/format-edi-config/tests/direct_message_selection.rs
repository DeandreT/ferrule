//! A message configuration names its one message. Compilation keeps ignoring
//! a component selection, but reports one that contradicts the declaration.

const CONFIG: &str = r#"<Config><Format standard="HL7"/><Elements>
  <Data name="Reading" type="string"/>
  <Segment name="ZRD"><Data ref="Reading"/></Segment>
</Elements><Message><MessageType>OBSERVATION</MessageType><Group name="OBSERVATION"><Segment ref="ZRD"/></Group></Message></Config>"#;

fn compile(selected: &[&str]) -> (String, Option<String>) {
    // A per-call counter keeps directories distinct on case-insensitive file systems
    // ("OBSERVATION" and "observation") while tests run in parallel.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "ferrule-direct-message-selection-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("readings.Config");
    std::fs::write(&path, CONFIG).unwrap();
    let selected = selected.iter().map(ToString::to_string).collect::<Vec<_>>();
    let result = format_edi_config::import_config(&path, &selected);
    let _ = std::fs::remove_dir_all(&root);
    let compiled = result.unwrap();
    (compiled.schema.name, compiled.unconsumed_selection)
}

#[test]
fn a_matching_or_absent_selection_is_consumed() {
    assert_eq!(compile(&[]), ("OBSERVATION".into(), None));
    assert_eq!(compile(&["OBSERVATION"]), ("OBSERVATION".into(), None));
}

#[test]
fn a_contradicting_selection_compiles_unchanged_and_is_reported() {
    for (selected, reported) in [
        (&["OTHER"][..], "OTHER"),
        (&["OBSERVATION", "OTHER"], "OTHER"),
        (&["observation"], "observation"),
    ] {
        assert_eq!(
            compile(selected),
            ("OBSERVATION".into(), Some(reported.into()))
        );
    }
}
