//! Borrowed per-format metadata views over [`SchemaNode`].
//!
//! [`SchemaNode`] keeps its flat JSON wire format and public fields for
//! saved-project compatibility. These zero-copy views group the XML-specific
//! and JSON-specific metadata fields so callers checking format exclusivity or
//! metadata presence do not repeat 15-field lists.

use crate::{
    ItemCountRange, JsonAllowedValues, JsonContainsConstraints, JsonDependentSchemaConstraints,
    JsonFormatAnnotations, JsonMultipleOfConstraints, JsonPatternConstraints,
    JsonPatternPropertyNames, JsonPropertyDependencies, JsonPropertyNameConstraints,
    JsonTupleLayout, NumericRange, PropertyCountRange, SchemaKind, SchemaNode, StringLengthRange,
    XmlAlternativeKind, XmlNamespace, XmlRepeatingChoice, XmlRepeatingSequence,
    XmlWildcardExcludedNames, XmlWildcardNamespaceConstraint, XmlWildcardProcessContents,
};

/// Borrowed view of all XML-specific metadata carried on a [`SchemaNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaXmlMetadata<'a> {
    pub namespace: Option<&'a XmlNamespace>,
    pub closed_source_selection: bool,
    pub name_alternatives: &'a [XmlNamespace],
    pub wildcard_namespace: Option<&'a XmlWildcardNamespaceConstraint>,
    pub wildcard_process_contents: XmlWildcardProcessContents,
    pub wildcard_excluded_names: Option<&'a XmlWildcardExcludedNames>,
    pub attribute: bool,
    pub text: bool,
    pub nillable: bool,
    pub optional: bool,
    pub attribute_required: bool,
    pub alternative_kind: XmlAlternativeKind,
    pub type_alternatives: bool,
    pub default_type: Option<&'a str>,
    pub repeating_sequences: &'a [XmlRepeatingSequence],
    pub repeating_choices: &'a [XmlRepeatingChoice],
    pub restricted_alternatives: &'a [String],
}

impl SchemaXmlMetadata<'_> {
    /// Whether any XML wildcard namespace, validation policy, or exclusion
    /// metadata is configured.
    pub fn has_wildcard(&self) -> bool {
        self.wildcard_namespace.is_some()
            || !self.wildcard_process_contents.is_skip()
            || self.wildcard_excluded_names.is_some()
    }

    /// Whether any flattened XML repeating sequence or choice compositor
    /// metadata is present.
    pub fn has_compositor_metadata(&self) -> bool {
        !self.repeating_sequences.is_empty() || !self.repeating_choices.is_empty()
    }

    /// Whether all XML-specific metadata fields are at their default values.
    pub fn is_empty(&self) -> bool {
        self.namespace.is_none()
            && !self.closed_source_selection
            && self.name_alternatives.is_empty()
            && !self.has_wildcard()
            && !self.attribute
            && !self.text
            && !self.nillable
            && !self.optional
            && !self.attribute_required
            && self.alternative_kind.is_xsi_type()
            && !self.type_alternatives
            && self.default_type.is_none()
            && !self.has_compositor_metadata()
            && self.restricted_alternatives.is_empty()
    }
}

/// Borrowed view of all JSON-specific metadata carried on a [`SchemaNode`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SchemaJsonMetadata<'a> {
    pub nullable: bool,
    pub container_nullable: bool,
    pub object_item_nullable: Option<bool>,
    pub array_wrapper: bool,
    pub tuple: Option<JsonTupleLayout>,
    pub any: bool,
    pub undeclared_property: bool,
    pub allowed_values: Option<&'a JsonAllowedValues>,
    pub numeric_range: Option<NumericRange>,
    pub multiple_of: Option<&'a JsonMultipleOfConstraints>,
    pub item_count_range: Option<ItemCountRange>,
    pub contains: Option<&'a JsonContainsConstraints>,
    pub dependent_schemas: Option<&'a JsonDependentSchemaConstraints>,
    pub property_count_range: Option<PropertyCountRange>,
    pub property_dependencies: Option<&'a JsonPropertyDependencies>,
    pub pattern_property_names: Option<&'a JsonPatternPropertyNames>,
    pub property_names: Option<&'a JsonPropertyNameConstraints>,
    pub unique_items: bool,
    pub string_length_range: Option<StringLengthRange>,
    pub patterns: Option<&'a JsonPatternConstraints>,
    pub formats: &'a JsonFormatAnnotations,
}

impl SchemaJsonMetadata<'_> {
    /// Whether any JSON nullability flag is set on this node.
    pub fn has_nullability(&self) -> bool {
        self.nullable || self.container_nullable || self.object_item_nullable.is_some()
    }

    /// Whether any JSON Schema scalar-value constraint or format annotation is
    /// present.
    pub fn has_scalar_constraints(&self) -> bool {
        self.allowed_values.is_some()
            || self.numeric_range.is_some()
            || self.multiple_of.is_some()
            || self.string_length_range.is_some()
            || self.patterns.is_some()
            || !self.formats.is_empty()
    }

    /// Whether any JSON Schema object-level constraint is present.
    pub fn has_object_constraints(&self) -> bool {
        self.dependent_schemas.is_some()
            || self.property_count_range.is_some()
            || self.property_dependencies.is_some()
            || self.pattern_property_names.is_some()
            || self.property_names.is_some()
    }

    /// Whether any JSON Schema array-level constraint is present.
    pub fn has_array_constraints(&self) -> bool {
        self.item_count_range.is_some() || self.contains.is_some() || self.unique_items
    }

    /// Whether any JSON Schema scalar, object, or array constraint is present.
    pub fn has_constraints(&self) -> bool {
        self.has_scalar_constraints()
            || self.has_object_constraints()
            || self.has_array_constraints()
    }

    /// Whether all JSON-specific metadata fields are at their default values.
    pub fn is_empty(&self) -> bool {
        !self.has_nullability()
            && !self.array_wrapper
            && self.tuple.is_none()
            && !self.any
            && !self.undeclared_property
            && !self.has_constraints()
    }
}

impl SchemaNode {
    /// Returns a borrowed view of all XML-specific metadata on this node.
    pub fn xml_metadata(&self) -> SchemaXmlMetadata<'_> {
        let restricted_alternatives = match &self.kind {
            SchemaKind::Group {
                xml_restricted_alternatives,
                ..
            } => xml_restricted_alternatives.as_slice(),
            SchemaKind::Scalar { .. } | SchemaKind::ScalarUnion { .. } => &[],
        };
        SchemaXmlMetadata {
            namespace: self.xml_namespace.as_ref(),
            closed_source_selection: self.xml_closed_source_selection,
            name_alternatives: &self.xml_name_alternatives,
            wildcard_namespace: self.xml_wildcard_namespace.as_ref(),
            wildcard_process_contents: self.xml_wildcard_process_contents,
            wildcard_excluded_names: self.xml_wildcard_excluded_names.as_ref(),
            attribute: self.attribute,
            text: self.text,
            nillable: self.nillable,
            optional: self.xml_optional,
            attribute_required: self.xml_attribute_required,
            alternative_kind: self.xml_alternative_kind,
            type_alternatives: self.xml_type_alternatives,
            default_type: self.xml_default_type.as_deref(),
            repeating_sequences: &self.xml_repeating_sequences,
            repeating_choices: &self.xml_repeating_choices,
            restricted_alternatives,
        }
    }

    /// Returns a borrowed view of all JSON-specific metadata on this node.
    pub fn json_metadata(&self) -> SchemaJsonMetadata<'_> {
        SchemaJsonMetadata {
            nullable: self.nullable,
            container_nullable: self.container_nullable,
            object_item_nullable: self.json_object_item_nullable,
            array_wrapper: self.json_array_wrapper,
            tuple: self.json_tuple,
            any: self.json_any,
            undeclared_property: self.json_undeclared_property,
            allowed_values: self.json_allowed_values.as_ref(),
            numeric_range: self.numeric_range,
            multiple_of: self.json_multiple_of.as_ref(),
            item_count_range: self.item_count_range,
            contains: self.json_contains.as_ref(),
            dependent_schemas: self.json_dependent_schemas.as_ref(),
            property_count_range: self.property_count_range,
            property_dependencies: self.json_property_dependencies.as_ref(),
            pattern_property_names: self.json_pattern_property_names.as_ref(),
            property_names: self.json_property_names.as_ref(),
            unique_items: self.json_unique_items,
            string_length_range: self.string_length_range,
            patterns: self.json_patterns.as_ref(),
            formats: &self.json_formats,
        }
    }

    /// Whether any XML-specific metadata is configured on this node.
    pub fn has_xml_metadata(&self) -> bool {
        !self.xml_metadata().is_empty()
    }

    /// Whether any JSON-specific metadata is configured on this node.
    pub fn has_json_metadata(&self) -> bool {
        !self.json_metadata().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        ItemCountRange, JsonTupleLayout, JsonTupleTail, ScalarType, SchemaNode, StringLengthRange,
        XmlNamespace, XmlWildcardNamespaceConstraint, XmlWildcardProcessContents,
    };

    #[test]
    fn metadata_views_report_empty_for_plain_nodes_and_isolate_format_groups() {
        let plain = SchemaNode::scalar("code", ScalarType::String);
        assert!(plain.xml_metadata().is_empty());
        assert!(plain.json_metadata().is_empty());
        assert!(!plain.has_xml_metadata());
        assert!(!plain.has_json_metadata());

        let mut xml_node = SchemaNode::group("Item", Vec::new());
        xml_node.xml_namespace = XmlNamespace::qualified("urn:example:order");
        xml_node.xml_wildcard_namespace = Some(XmlWildcardNamespaceConstraint::Any);
        xml_node.xml_wildcard_process_contents = XmlWildcardProcessContents::Lax;
        assert!(xml_node.has_xml_metadata());
        assert!(xml_node.xml_metadata().has_wildcard());
        assert!(!xml_node.has_json_metadata());

        let mut json_node = SchemaNode::scalar("label", ScalarType::String).repeating();
        json_node.nullable = true;
        json_node.string_length_range = StringLengthRange::new(1, Some(32));
        json_node.item_count_range = ItemCountRange::new(1, Some(10));
        json_node.json_unique_items = true;
        assert!(json_node.has_json_metadata());
        assert!(!json_node.has_xml_metadata());
        let json = json_node.json_metadata();
        assert!(json.has_nullability());
        assert!(json.has_scalar_constraints());
        assert!(json.has_array_constraints());
        assert!(!json.has_object_constraints());
        assert!(json.has_constraints());

        let mut tuple_group = SchemaNode::group("Tuple", Vec::new());
        tuple_group.json_tuple = Some(JsonTupleLayout {
            length: ItemCountRange::new(1, Some(1)),
            tail: JsonTupleTail::Closed,
        });
        assert!(tuple_group.has_json_metadata());
        assert!(!tuple_group.json_metadata().has_constraints());
    }
}
