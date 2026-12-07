use ir::{JsonNullability, SchemaKind, SchemaNode};

pub(super) struct Selection {
    pub(super) schema: SchemaNode,
    pub(super) terminal_item: bool,
}

/// Project only the supported object-item schema. The physical source keeps
/// its original collection schema; this view is used only after the edge proof.
pub(in crate::import) fn item_schema(array: &SchemaNode) -> Option<SchemaNode> {
    if item_refusal(array).is_some() {
        return None;
    }
    let mut item = array.clone();
    item.repeating = false;
    item.item_count_range = None;
    // The owned iteration admits an object before this transient view is used.
    // The reader continues to use the complete, nullable collection schema.
    item.container_nullable = false;
    item.json_object_item_nullable = None;
    Some(item)
}

fn is_singleton_item_count_range(range: ir::ItemCountRange) -> bool {
    range.minimum() <= 1 && range.maximum() == Some(1)
}

pub(in crate::import) fn item_refusal(array: &SchemaNode) -> Option<&'static str> {
    if !array.repeating
        || !matches!(array.kind, SchemaKind::Group { .. })
        || array.json_array_wrapper
        || array.json_tuple.is_some()
        || !array.alternatives().is_empty()
        || array.recursive_ref.is_some()
    {
        return Some("selected root is an array; terminal item requires one declared object type");
    }
    if !matches!(
        array.effective_json_nullability(),
        Ok(JsonNullability::Array { .. })
    ) {
        return Some("selected root is an array; its JSON null layers are unsupported");
    }
    if array
        .item_count_range
        .is_some_and(|range| !is_singleton_item_count_range(range))
        || array.json_unique_items
        || array.json_contains.is_some()
    {
        return Some(
            "selected root is an array; terminal item selection with array assertions is unsupported",
        );
    }
    None
}

pub(in crate::import) fn protocol_namespace_matches(
    root: roxmltree::Node<'_, '_>,
    entry: roxmltree::Node<'_, '_>,
) -> bool {
    let Some(slot) = entry.attribute("ns") else {
        return true;
    };
    let Ok(slot) = slot.parse::<usize>() else {
        return false;
    };
    root.children()
        .find(|node| node.has_tag_name("header"))
        .and_then(|header| {
            header
                .children()
                .find(|node| node.has_tag_name("namespaces"))
        })
        .and_then(|namespaces| {
            namespaces
                .children()
                .filter(|node| node.has_tag_name("namespace"))
                .nth(slot)
        })
        .is_some_and(|namespace| {
            namespace
                .attribute("uid")
                .is_none_or(|uri| uri.is_empty() || uri == "http://www.altova.com/mapforce")
        })
}

/// Static whole-mapping `<entry name="compute-when"><setting value="once"/></entry>`
/// carries no dynamic scope trigger (matching XML variables with `compute_when_key: None`).
pub(super) fn is_static_compute_when_once(
    root: roxmltree::Node<'_, '_>,
    entry: roxmltree::Node<'_, '_>,
) -> bool {
    if !entry.has_tag_name("entry")
        || entry.tag_name().namespace().is_some()
        || entry.attribute("name") != Some("compute-when")
        || !entry
            .attributes()
            .all(|attr| attr.namespace().is_none() && matches!(attr.name(), "name" | "ns"))
        || !protocol_namespace_matches(root, entry)
        || entry
            .children()
            .any(|node| node.is_text() && node.text().is_some_and(|text| !text.trim().is_empty()))
    {
        return false;
    }
    let children = entry
        .children()
        .filter(roxmltree::Node::is_element)
        .collect::<Vec<_>>();
    let [setting] = children.as_slice() else {
        return false;
    };
    if !setting.has_tag_name("setting")
        || setting.tag_name().namespace().is_some()
        || setting.attributes().len() != 1
        || setting.attribute("value") != Some("once")
        || setting.attributes().any(|attr| attr.namespace().is_some())
        || setting.children().any(|node| {
            node.is_element()
                || (node.is_text() && node.text().is_some_and(|text| !text.trim().is_empty()))
        })
    {
        return false;
    }
    let compute_when_count = root
        .children()
        .filter(|node| node.has_tag_name("entry") && node.attribute("name") == Some("compute-when"))
        .count();
    let has_document_sibling = root
        .children()
        .any(|node| node.has_tag_name("entry") && node.attribute("name") == Some("document"));
    compute_when_count == 1 && has_document_sibling
}

/// Variable selections describe a value below the schema document; structural
/// views in the saved path do not become property names.
pub(super) fn select(
    data: roxmltree::Node<'_, '_>,
    schema: &SchemaNode,
) -> Result<Option<Selection>, &'static str> {
    let parameters = data
        .children()
        .filter(|node| {
            node.has_tag_name("parameter") && node.attribute("usageKind") == Some("variable")
        })
        .collect::<Vec<_>>();
    let parameter = match parameters.as_slice() {
        [] => return Ok(None),
        [parameter] => *parameter,
        _ => return Err("variable must have one declared parameter"),
    };
    let mut has_compute_when_once = false;
    for root in data.children().filter(|node| node.has_tag_name("root")) {
        for entry in root.children().filter(|node| node.has_tag_name("entry")) {
            match entry.attribute("name") {
                Some("parent-context") => {
                    return Err(
                        "compute-when and parent-context controls require a separate scope contract",
                    );
                }
                Some("compute-when") => {
                    if !is_static_compute_when_once(root, entry) {
                        return Err(
                            "compute-when and parent-context controls require a separate scope contract",
                        );
                    }
                    has_compute_when_once = true;
                }
                _ => {}
            }
        }
    }
    let roots = parameter
        .children()
        .filter(|node| node.has_tag_name("root"))
        .collect::<Vec<_>>();
    let mut terminal_item = false;
    let selected = match roots.as_slice() {
        [] if schema.repeating => return Err("selected root is an array"),
        [] => schema,
        [root] => {
            let entries = root
                .children()
                .filter(|node| node.has_tag_name("entry"))
                .collect::<Vec<_>>();
            if entries.is_empty() || entries.len() > 64 {
                return Err("selection must contain between one and 64 path entries");
            }
            let mut selected = schema;
            let mut expects_item = false;
            let mut item_view = false;
            let mut terminal_array = false;
            for (index, entry) in entries.iter().enumerate() {
                if entry.children().any(|node| node.has_tag_name("entry")) {
                    return Err("selection must be one flat declared path");
                }
                if expects_item {
                    if entry.attribute("type") != Some("json-item")
                        || entry.attribute("name") != Some("item")
                    {
                        return Err("array view must be followed by its canonical item role");
                    }
                    expects_item = false;
                    item_view = true;
                    continue;
                }
                match (entry.attribute("type"), entry.attribute("name")) {
                    (None, Some("root")) if index == 0 => {}
                    (None, Some("object"))
                        if (!selected.repeating || item_view)
                            && matches!(selected.kind, SchemaKind::Group { .. }) => {}
                    (None, Some("array"))
                        if selected.repeating
                            && !item_view
                            && !selected.json_array_wrapper
                            && selected.alternatives().is_empty()
                            && matches!(selected.kind, SchemaKind::Group { .. }) =>
                    {
                        terminal_array = index + 1 == entries.len();
                        expects_item = !terminal_array;
                    }
                    (Some("json-property"), Some(name)) => {
                        if selected.repeating && !item_view {
                            return Err("selection crosses an array");
                        }
                        if !selected.alternatives().is_empty() {
                            return Err("selection crosses alternative object views");
                        }
                        selected = selected
                            .child(name)
                            .ok_or("selected property is absent from its schema")?;
                        item_view = false;
                    }
                    _ => return Err("selection has an unsupported structural view"),
                }
            }
            if expects_item {
                return Err("array view must be followed by its canonical item role");
            }
            terminal_item = selected.repeating
                && item_view
                && entries
                    .iter()
                    .rev()
                    .take(3)
                    .map(|entry| (entry.attribute("type"), entry.attribute("name")))
                    .eq([
                        (None, Some("object")),
                        (Some("json-item"), Some("item")),
                        (None, Some("array")),
                    ]);
            if terminal_item && has_compute_when_once {
                return Err(
                    "compute-when and parent-context controls require a separate scope contract",
                );
            }
            if terminal_item && !plain_selector(*root) {
                return Err("terminal item selection contains unsupported metadata");
            }
            if terminal_item {
                if let Some(reason) = item_refusal(selected) {
                    return Err(reason);
                }
            } else if selected.repeating && !terminal_array {
                return Err("selected root is an array");
            }
            selected
        }
        _ => return Err("selection contains multiple roots"),
    };
    if selected.repeating
        && (selected.json_array_wrapper
            || !selected.alternatives().is_empty()
            || !matches!(selected.kind, SchemaKind::Group { .. }))
    {
        return Err("selected root is an array");
    }
    Ok(Some(Selection {
        schema: selected.clone(),
        terminal_item,
    }))
}

pub(in crate::import) fn plain_selector(root: roxmltree::Node<'_, '_>) -> bool {
    root.tag_name().namespace().is_none()
        && root.attributes().len() == 0
        && root
            .children()
            .filter(roxmltree::Node::is_element)
            .all(|entry| {
                entry.has_tag_name("entry")
                    && entry.tag_name().namespace().is_none()
                    && !entry.children().any(|child| child.is_element())
                    && entry.attributes().all(|attr| {
                        attr.namespace().is_none() && matches!(attr.name(), "name" | "type")
                    })
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(path: &str, schema: &SchemaNode) -> Result<Option<SchemaNode>, &'static str> {
        let text = format!(
            "<data><parameter usageKind=\"variable\"><root>{path}</root></parameter></data>"
        );
        let document = roxmltree::Document::parse(&text).unwrap();
        select(document.root_element(), schema).map(|selection| selection.map(|view| view.schema))
    }

    fn schema() -> SchemaNode {
        let value = SchemaNode::scalar("Value", ir::ScalarType::Int)
            .with_numeric_range(ir::NumericRange::Integer(
                ir::IntegerRange::new(Some(-5), Some(10)).unwrap(),
            ))
            .unwrap();
        SchemaNode::group(
            "Dictionary",
            vec![
                SchemaNode::group("Rows", vec![SchemaNode::group("Header", vec![value])])
                    .repeating()
                    .with_item_count_range(ir::ItemCountRange::new(2, Some(4)).unwrap())
                    .unwrap(),
            ],
        )
    }

    const PREFIX: &str = "<entry name=\"root\"/><entry name=\"object\"/><entry name=\"Rows\" type=\"json-property\"/>";
    const ITEM: &str =
        "<entry name=\"array\"/><entry name=\"item\" type=\"json-item\"/><entry name=\"object\"/>";
    const CHILD: &str = "<entry name=\"Header\" type=\"json-property\"/><entry name=\"object\"/>";

    #[test]
    fn array_descendant_selection_retains_the_complete_independent_schema() {
        let expected = SchemaNode::group(
            "Header",
            vec![
                SchemaNode::scalar("Value", ir::ScalarType::Int)
                    .with_numeric_range(ir::NumericRange::Integer(
                        ir::IntegerRange::new(Some(-5), Some(10)).unwrap(),
                    ))
                    .unwrap(),
            ],
        );
        assert_eq!(
            resolve(&format!("{PREFIX}{ITEM}{CHILD}"), &schema()).unwrap(),
            Some(expected)
        );
    }

    #[test]
    fn terminal_array_selection_retains_repetition_and_complete_facets() {
        let mut schema = schema();
        if let SchemaKind::Group { children, .. } = &mut schema.kind {
            children[0].json_unique_items = true;
        }
        let value = SchemaNode::scalar("Value", ir::ScalarType::Int)
            .with_numeric_range(ir::NumericRange::Integer(
                ir::IntegerRange::new(Some(-5), Some(10)).unwrap(),
            ))
            .unwrap();
        let mut expected =
            SchemaNode::group("Rows", vec![SchemaNode::group("Header", vec![value])])
                .repeating()
                .with_item_count_range(ir::ItemCountRange::new(2, Some(4)).unwrap())
                .unwrap();
        expected.json_unique_items = true;
        assert_eq!(
            resolve(&format!("{PREFIX}<entry name=\"array\"/>"), &schema).unwrap(),
            Some(expected)
        );
        assert!(resolve(&format!("{PREFIX}{ITEM}"), &schema).is_err());
        assert!(resolve(PREFIX, &schema).is_err());
    }

    #[test]
    fn array_descendant_selection_refuses_unpaired_items_and_repeating_roots() {
        let suffixes = [
            format!("<entry name=\"array\"/>{CHILD}"),
            format!("<entry name=\"array\"/><entry name=\"wrong\" type=\"json-item\"/>{CHILD}"),
            format!("<entry name=\"array\"/><entry name=\"item\"/>{CHILD}"),
            format!("<entry name=\"item\" type=\"json-item\"/>{CHILD}"),
            format!("{ITEM}<entry name=\"item\" type=\"json-item\"/>{CHILD}"),
            ITEM.into(),
            CHILD.into(),
        ];
        for suffix in suffixes {
            assert!(
                resolve(&format!("{PREFIX}{suffix}"), &schema()).is_err(),
                "{suffix}"
            );
        }
        let inner =
            SchemaNode::group("item", vec![SchemaNode::group("Header", vec![])]).repeating();
        let mut outer = SchemaNode::group("Rows", vec![inner]).repeating();
        outer.json_array_wrapper = true;
        let wrapped = SchemaNode::group("Dictionary", vec![outer]);
        assert!(resolve(&format!("{PREFIX}{ITEM}{CHILD}"), &wrapped).is_err());
        let row = SchemaNode::group(
            "Rows",
            vec![
                SchemaNode::group("Header", vec![]),
                SchemaNode::group("Other", vec![]),
            ],
        )
        .with_alternatives(vec![
            ir::GroupAlternative {
                name: "a".into(),
                members: vec!["Header".into()],
                required: vec![],
                constraints: vec![],
            },
            ir::GroupAlternative {
                name: "b".into(),
                members: vec!["Other".into()],
                required: vec![],
                constraints: vec![],
            },
        ])
        .unwrap()
        .repeating();
        let alternative = SchemaNode::group("Dictionary", vec![row]);
        assert!(resolve(&format!("{PREFIX}{ITEM}{CHILD}"), &alternative).is_err());
    }

    #[test]
    fn static_compute_when_once_is_admitted_on_array_and_object_variables_only() {
        let schema = schema();
        let headers = "<header><namespaces><namespace/><namespace uid=\"http://www.altova.com/mapforce\"/></namespaces></header>";
        let array_param = format!(
            "<parameter usageKind=\"variable\"><root>{PREFIX}<entry name=\"array\"/></root></parameter>"
        );
        let item_param =
            format!("<parameter usageKind=\"variable\"><root>{PREFIX}{ITEM}</root></parameter>");
        let object_param = format!(
            "<parameter usageKind=\"variable\"><root>{PREFIX}{ITEM}{CHILD}</root></parameter>"
        );

        for root_body in [
            "<entry name=\"compute-when\"><setting value=\"once\"/></entry><entry name=\"document\"/>",
            &format!(
                "{headers}<entry name=\"compute-when\" ns=\"1\"><setting value=\"once\"/></entry><entry name=\"document\" ns=\"1\"/>"
            ),
        ] {
            for param in [&array_param, &object_param] {
                let text = format!("<data><root>{root_body}</root>{param}</data>");
                let doc = roxmltree::Document::parse(&text).unwrap();
                let sel = select(doc.root_element(), &schema).unwrap().unwrap();
                assert!(!sel.terminal_item);
            }
            // Terminal item variables still require their separate scope contract.
            let text = format!("<data><root>{root_body}</root>{item_param}</data>");
            let doc = roxmltree::Document::parse(&text).unwrap();
            assert_eq!(
                select(doc.root_element(), &schema).err(),
                Some("compute-when and parent-context controls require a separate scope contract")
            );
        }

        for invalid_root in [
            "<entry name=\"compute-when\" inpkey=\"60\"/><entry name=\"document\"/>",
            "<entry name=\"compute-when\" inpkey=\"60\"><setting value=\"once\"/></entry><entry name=\"document\"/>",
            "<entry name=\"compute-when\"><setting value=\"per-item\"/></entry><entry name=\"document\"/>",
            "<entry name=\"compute-when\"/><entry name=\"document\"/>",
            "<entry name=\"compute-when\"><setting value=\"once\"/></entry>",
            "<entry name=\"compute-when\"><setting value=\"once\"/></entry><entry name=\"compute-when\"><setting value=\"once\"/></entry><entry name=\"document\"/>",
            "<header><namespaces><namespace/><namespace uid=\"http://example.invalid/ns\"/></namespaces></header><entry name=\"compute-when\" ns=\"1\"><setting value=\"once\"/></entry><entry name=\"document\"/>",
            "<entry name=\"compute-when\" ns=\"9\"><setting value=\"once\"/></entry><entry name=\"document\"/>",
            "<entry name=\"parent-context\" inpkey=\"90\"/><entry name=\"document\"/>",
        ] {
            let text = format!("<data><root>{invalid_root}</root>{array_param}</data>");
            let doc = roxmltree::Document::parse(&text).unwrap();
            assert_eq!(
                select(doc.root_element(), &schema).err(),
                Some("compute-when and parent-context controls require a separate scope contract"),
                "{invalid_root}"
            );
        }
    }

    #[test]
    fn terminal_item_admits_singleton_bounds_and_refuses_multi_item_assertions() {
        let make = |range: Option<ir::ItemCountRange>| {
            let mut rows = SchemaNode::group(
                "Rows",
                vec![SchemaNode::scalar("Code", ir::ScalarType::String)],
            )
            .repeating();
            rows.item_count_range = range;
            SchemaNode::group("Root", vec![rows])
        };
        let path = format!("{PREFIX}{ITEM}");
        let text = format!(
            "<data><parameter usageKind=\"variable\"><root>{path}</root></parameter></data>"
        );
        let doc = roxmltree::Document::parse(&text).unwrap();

        for admitted in [
            None,
            ir::ItemCountRange::new(1, Some(1)),
            ir::ItemCountRange::new(0, Some(1)),
        ] {
            let root = make(admitted);
            let sel = select(doc.root_element(), &root).unwrap().unwrap();
            assert!(sel.terminal_item);
            let projected = item_schema(&sel.schema).unwrap();
            assert!(!projected.repeating);
            assert!(projected.item_count_range.is_none());
            assert!(projected.item_count_range_is_valid());
        }

        for refused in [
            ir::ItemCountRange::new(0, Some(2)),
            ir::ItemCountRange::new(1, None),
            ir::ItemCountRange::new(2, Some(4)),
        ] {
            let root = make(refused);
            assert_eq!(
                select(doc.root_element(), &root).err(),
                Some(
                    "selected root is an array; terminal item selection with array assertions is unsupported"
                )
            );
        }
    }
}
