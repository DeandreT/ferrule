//! Cross-check a complete physical tuple declaration before assigning paths.
use ir::{SchemaKind, SchemaNode};
use roxmltree::Node;
use std::collections::{BTreeMap, BTreeSet};

/// Check the physical tree before using local-name lookups. Include
/// FileInstance/document: the ordinary JSON reader strips these wrappers.
pub(super) fn check_xml(root: Node<'_, '_>) -> Result<(), &'static str> {
    for node in root.descendants() {
        if node.is_element() {
            if node.tag_name().namespace().is_some() {
                return Err("JSON tuple entry tree contains a namespaced element");
            }
            if node.attributes().any(|attr| attr.namespace().is_some()) {
                return Err("JSON tuple entry tree contains a namespaced attribute");
            }
        } else if node.is_text()
            && node.text().is_some_and(|text| {
                !text
                    .bytes()
                    .all(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
            })
        {
            return Err("JSON tuple entry tree contains non-whitespace character data");
        } else if node.is_pi() {
            return Err("JSON tuple entry tree contains a processing instruction");
        }
    }
    Ok(())
}

fn entries<'a, 'b>(n: Node<'a, 'b>) -> Vec<Node<'a, 'b>> {
    n.children().filter(|x| x.has_tag_name("entry")).collect()
}

/// The ordinary JSON reader follows the first entry at each wrapper. A tuple
/// projection must account for the whole path before assigning positional ports.
pub(super) fn check_wrapper_path<'a, 'input>(
    root: Node<'a, 'input>,
    mut selected: Node<'a, 'input>,
) -> Result<(), &'static str> {
    for expected in [Some("document"), Some("FileInstance"), None] {
        let parent = selected.parent().ok_or("missing JSON tuple root")?;
        if parent.attribute("inpkey").is_some()
            || parent.attribute("outkey").is_some()
            || parent.attribute("clone").is_some()
        {
            return Err("JSON tuple wrapper has its own port or clone");
        }
        if expected.is_some()
            && (!parent.has_tag_name("entry") || parent.attribute("name") != expected)
            || expected.is_none() && parent != root
        {
            return Err("JSON tuple wrapper does not follow FileInstance/document/root");
        }
        let mut children = parent.children().filter(|n| n.is_element()).peekable();
        // A schema header cannot own an entry or a second set of ports.
        if parent == root
            && let Some(header) = children.next_if(|n| n.has_tag_name("header"))
            && header.descendants().any(|node| {
                node.has_tag_name("entry")
                    || node.has_attribute("inpkey")
                    || node.has_attribute("outkey")
            })
        {
            return Err("JSON tuple wrapper header contains a port or entry");
        }
        if children.next() != Some(selected) || children.next().is_some() {
            return Err("JSON tuple wrapper does not have exactly one document branch");
        }
        selected = parent;
    }
    Ok(())
}

pub(super) fn ports(
    entry: Node<'_, '_>,
    schema: &SchemaNode,
    source: bool,
) -> Option<BTreeMap<u32, Vec<String>>> {
    if !crate::json_tuple_entries::supports_document(schema)
        || entry.attribute("name") != Some("root")
        || entry.attribute("type").is_some()
    {
        return None;
    }
    let objects = entries(entry);
    let [object] = objects.as_slice() else {
        return None;
    };
    let SchemaKind::Group { children, .. } = &schema.kind else {
        return None;
    };
    if object.attribute("name") != Some("object") || object.attribute("type").is_some() {
        return None;
    }
    let attr = if source { "outkey" } else { "inpkey" };
    let mut ports = BTreeMap::new();
    let mut accounted = BTreeSet::new();
    if let Some(raw) = object.attribute(attr) {
        ports.insert(raw.parse().ok()?, vec![]);
        accounted.insert(object.range().start);
    }
    let props = entries(*object);
    if props.len() != children.len() {
        return None;
    }
    let mut names = BTreeSet::new();
    for prop in props {
        let name = prop.attribute("name")?;
        if prop.attribute("type") != Some("json-property") || !names.insert(name) {
            return None;
        }
        let tuple = schema.child(name)?.json_tuple_frame()?;
        let arrays = entries(prop);
        let [array] = arrays.as_slice() else {
            return None;
        };
        if array.attribute("name") != Some("array") || array.attribute("type").is_some() {
            return None;
        }
        let roles = entries(*array);
        if roles.len() != tuple.members.len() + usize::from(tuple.rest.is_some()) {
            return None;
        }
        for (i, (role, member)) in roles
            .iter()
            .zip(tuple.members.iter().chain(tuple.rest))
            .enumerate()
        {
            let physical = crate::json_tuple_entries::role_name(i, member);
            if role.attribute("name") != Some(physical.as_str())
                || role.attribute("type") != Some("json-item")
            {
                return None;
            }
            let leaves = entries(*role);
            let [leaf] = leaves.as_slice() else {
                return None;
            };
            if leaf.attribute("name") != crate::json_tuple_entries::leaf_name(member)
                || leaf.attribute("type").is_some()
                || !entries(*leaf).is_empty()
            {
                return None;
            }
            let key = leaf.attribute(attr)?.parse().ok()?;
            if ports
                .insert(key, vec![name.to_owned(), member.name.clone()])
                .is_some()
            {
                return None;
            }
            accounted.insert(leaf.range().start);
        }
    }
    let opposite = if source { "inpkey" } else { "outkey" };
    if entry.descendants().filter(|n| n.is_element()).any(|n| {
        !n.has_tag_name("entry")
            || n.attribute("clone").is_some()
            || n.attribute(opposite).is_some()
            || (n.attribute(attr).is_some() && !accounted.contains(&n.range().start))
            || n.attributes()
                .any(|a| !matches!(a.name(), "name" | "type" | "expanded" | "inpkey" | "outkey"))
    }) {
        return None;
    }
    Some(ports)
}
