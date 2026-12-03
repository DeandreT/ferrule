use codegen_runtime::{AggregateFunction as Op, RuntimeError, Value, aggregate};

#[test]
fn distinct_text_count_is_ordinal_nullable_and_bounded_per_call() {
    let op = Op::CountDistinctText;
    let values = [
        Value::Null,
        Value::String("".into()),
        Value::String("a".into()),
        Value::String("A".into()),
        Value::String("a".into()),
        Value::xml_nil(),
    ];
    assert_eq!(aggregate(op, &values, None).unwrap(), Value::Int(3));
    assert!(matches!(
        aggregate(op, &[Value::Bool(false)], None),
        Err(RuntimeError::AggregateUnsupportedScalar {
            function: Op::CountDistinctText,
            found: "bool"
        })
    ));
    assert!(matches!(
        aggregate(op, &[], Some(Value::Null)),
        Err(RuntimeError::Function(
            codegen_runtime::FunctionError::InvalidArgument {
                function: "count_distinct_text",
                message: "does not accept an argument",
            }
        ))
    ));
    let mut many: Vec<_> = (0..4096).map(|i| Value::String(i.to_string())).collect();
    many.push(many[0].clone());
    assert_eq!(aggregate(op, &many, None).unwrap(), Value::Int(4096));
    many.push(Value::String("new".into()));
    assert!(matches!(
        aggregate(op, &many, None),
        Err(RuntimeError::Function(
            codegen_runtime::FunctionError::InvalidArgument {
                function: "count_distinct_text",
                message: "exceeds 4096 distinct values",
            }
        ))
    ));
    assert_eq!(aggregate(op, &[], None).unwrap(), Value::Int(0));
}
