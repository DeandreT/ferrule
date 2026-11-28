use format_xml::{XmlFormatError, from_str};
use ir::{Instance, ScalarType, SchemaNode, Value};

#[test]
fn string_scalar_reads_only_the_first_direct_text_node() {
    let schema = SchemaNode::scalar("value", ScalarType::String);
    for (xml, expected) in [
        ("<value><part>inner</part>blue</value>", "blue"),
        ("<value>red<part/>blue</value>", "red"),
        ("<value><part>inner</part></value>", ""),
        ("<value/>", ""),
        ("<value> \t<part/>blue</value>", " \t"),
        (
            "<value><!--note--><?step next?><![CDATA[r<g]]>&amp;b<!--break-->z</value>",
            "r<g&b",
        ),
        ("<value>a<![CDATA[b]]>&amp;c<?step next?>z</value>", "ab&c"),
    ] {
        assert_eq!(
            from_str(xml, &schema).unwrap(),
            Instance::Scalar(Value::String(expected.into())),
            "{xml}"
        );
    }
}

#[test]
fn empty_cdata_does_not_hide_the_first_text_run() {
    let schema = SchemaNode::scalar("value", ScalarType::String);
    for (xml, expected) in [
        ("<value><![CDATA[]]><part/>blue</value>", "blue"),
        (
            "<value><![CDATA[]]><!--note--><?step next?>blue</value>",
            "blue",
        ),
        ("<value><![CDATA[]]></value>", ""),
    ] {
        assert_eq!(
            from_str(xml, &schema).unwrap(),
            Instance::Scalar(Value::String(expected.into())),
            "{xml}"
        );
    }
}

#[test]
fn selected_text_uses_the_declared_scalar_conversion() {
    let mut schema = SchemaNode::scalar("count", ScalarType::Int);
    schema.default = Some("8".into());
    for (xml, expected) in [
        ("<count><part/> 3 </count>", 3),
        ("<count><part>3</part></count>", 8),
    ] {
        assert_eq!(
            from_str(xml, &schema).unwrap(),
            Instance::Scalar(Value::Int(expected))
        );
    }
    assert!(matches!(
        from_str("<count><part/>bad<part/>3</count>", &schema),
        Err(XmlFormatError::ScalarParse { name, value, .. }) if name == "count" && value == "bad"
    ));
}

#[test]
fn empty_cdata_uses_the_default_only_without_later_text() {
    let mut schema = SchemaNode::scalar("count", ScalarType::Int);
    schema.default = Some("8".into());
    for (xml, expected) in [
        ("<count><![CDATA[]]><part/> 3 </count>", 3),
        ("<count><![CDATA[]]><part/></count>", 8),
    ] {
        assert_eq!(
            from_str(xml, &schema).unwrap(),
            Instance::Scalar(Value::Int(expected)),
            "{xml}"
        );
    }
}

#[test]
fn fixed_value_checks_the_selected_text_run() {
    let mut schema = SchemaNode::scalar("code", ScalarType::String);
    schema.fixed = Some("blue".into());
    assert_eq!(
        from_str("<code><part/>blue</code>", &schema).unwrap(),
        Instance::Scalar(Value::String("blue".into()))
    );
    assert!(matches!(
        from_str("<code><part/>red<part/>blue</code>", &schema),
        Err(XmlFormatError::FixedValue { name, expected, got })
            if name == "code" && expected == "blue" && got == "red"
    ));
}
