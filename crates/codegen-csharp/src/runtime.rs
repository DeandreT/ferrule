pub(crate) const DYNAMIC_INPUT_DOCUMENT_OUTPUTS_SOURCE: (&str, &str) = (
    "Runtime/FerruleXml.DynamicInputDocumentOutputs.cs",
    include_str!(
        "../../../runtime/csharp/Ferrule.Runtime/FerruleXml.DynamicInputDocumentOutputs.cs"
    ),
);

pub(crate) const SOURCES: [(&str, &str); 106] = [
    (
        "Runtime/FerruleSourceContract.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleSourceContract.cs"),
    ),
    (
        "Runtime/FerruleSourceOrigin.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleSourceOrigin.cs"),
    ),
    (
        "Runtime/FerruleBasicGeneratedItems.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleBasicGeneratedItems.cs"),
    ),
    (
        "Runtime/Json/FerruleJsonSourceOccurrence.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJsonSourceOccurrence.cs"),
    ),
    (
        "Runtime/Json/FerruleJsonSourceDocument.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJsonSourceDocument.cs"),
    ),
    (
        "Runtime/FerruleBasicGroupBy.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleBasicGroupBy.cs"),
    ),
    (
        "Runtime/FerruleOwnedDynamicField.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleOwnedDynamicField.cs"),
    ),
    (
        "Runtime/FerruleOwnedDynamicLoading.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleOwnedDynamicLoading.cs"),
    ),
    (
        "Runtime/FerruleXml.DynamicInputDocumentSet.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleXml.DynamicInputDocumentSet.cs"
        ),
    ),
    (
        "Runtime/FerruleXml.InputDocumentOutputs.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.InputDocumentOutputs.cs"),
    ),
    (
        "Runtime/FerruleXml.InputDocumentSet.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.InputDocumentSet.cs"),
    ),
    (
        "Runtime/FerruleXml.DynamicSources.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.DynamicSources.cs"),
    ),
    (
        "Runtime/FerruleXml.InputSet.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.InputSet.cs"),
    ),
    (
        "Runtime/FerruleXml.DocumentOutputs.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.DocumentOutputs.cs"),
    ),
    (
        "Runtime/FerruleXml.DocumentSet.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.DocumentSet.cs"),
    ),
    (
        "Runtime/FerruleXml.OutputSet.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.OutputSet.cs"),
    ),
    (
        "Runtime/FerruleTargetSelection.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleTargetSelection.cs"),
    ),
    (
        "Runtime/FerruleRuntimeException.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleRuntimeException.cs"),
    ),
    (
        "Runtime/FerruleFilterMap.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFilterMap.cs"),
    ),
    (
        "Runtime/FerruleExecutionContext.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleExecutionContext.cs"),
    ),
    (
        "Runtime/FerruleInvocationCounters.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleInvocationCounters.cs"),
    ),
    (
        "Runtime/FerruleFailures.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFailures.cs"),
    ),
    (
        "Runtime/FerruleDynamicDocuments.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleDynamicDocuments.cs"),
    ),
    (
        "Runtime/FerruleDynamicTargets.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleDynamicTargets.cs"),
    ),
    (
        "Runtime/FerruleDynamicSources.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleDynamicSources.cs"),
    ),
    (
        "Runtime/FerruleValue.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleValue.cs"),
    ),
    (
        "Runtime/FerruleDecimal96.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleDecimal96.cs"),
    ),
    (
        "Runtime/FerruleValueMaps.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleValueMaps.cs"),
    ),
    (
        "Runtime/FerruleUserFunctions.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleUserFunctions.cs"),
    ),
    (
        "Runtime/FerruleInstance.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleInstance.cs"),
    ),
    (
        "Runtime/FerruleEmbeddedSchema.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleEmbeddedSchema.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.SchemaParser.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.SchemaParser.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.SchemaConstraints.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.SchemaConstraints.cs"
        ),
    ),
    (
        "Runtime/Json/FerruleJson.Reader.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.Reader.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.Writer.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.Writer.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.Validation.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.Validation.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.SchemaNode.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.SchemaNode.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.AllowedValues.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.AllowedValues.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.Canonical.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.Canonical.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.Contains.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.Contains.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.DependentSchemas.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.DependentSchemas.cs"
        ),
    ),
    (
        "Runtime/Json/FerruleJson.MultipleOf.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.MultipleOf.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.ObjectOpenness.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.ObjectOpenness.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.Patterns.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.Patterns.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.PatternProperties.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.PatternProperties.cs"
        ),
    ),
    (
        "Runtime/Json/FerruleJson.Prepared.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.Prepared.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.PropertyCounts.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.PropertyCounts.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.PropertyDependencies.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.PropertyDependencies.cs"
        ),
    ),
    (
        "Runtime/Json/FerruleJson.PropertyNames.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.PropertyNames.cs"),
    ),
    (
        "Runtime/Json/FerruleJson.UniqueItems.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json/FerruleJson.UniqueItems.cs"),
    ),
    (
        "Runtime/FerruleFunctions.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.cs"),
    ),
    (
        "Runtime/FerruleDelimitedText.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleDelimitedText.cs"),
    ),
    (
        "Runtime/FerruleFunctions.Json.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.Json.cs"),
    ),
    (
        "Runtime/FerruleFunctions.Numeric.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.Numeric.cs"),
    ),
    (
        "Runtime/FerruleFunctions.Decimal.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.Decimal.cs"),
    ),
    (
        "Runtime/FerruleFunctions.FormatNumber.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.FormatNumber.cs"),
    ),
    (
        "Runtime/FerruleFunctions.DateTime.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.DateTime.cs"),
    ),
    (
        "Runtime/FerruleFunctions.DateTimeAdd.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.DateTimeAdd.cs"),
    ),
    (
        "Runtime/FerruleFunctions.DateTimePictures.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.DateTimePictures.cs"
        ),
    ),
    (
        "Runtime/FerruleFunctions.DateTimeFormatting.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.DateTimeFormatting.cs"
        ),
    ),
    (
        "Runtime/FerruleFunctions.EdifactDateTime.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.EdifactDateTime.cs"),
    ),
    (
        "Runtime/FerruleFunctions.Strings.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.Strings.cs"),
    ),
    (
        "Runtime/FerruleUnicodeCasing.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleUnicodeCasing.cs"),
    ),
    (
        "Runtime/FerruleUnicodeCasing.Tables.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleUnicodeCasing.Tables.cs"),
    ),
    (
        "Runtime/FerruleScalarRegex.Properties.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.Properties.cs"),
    ),
    (
        "Runtime/FerruleScalarRegex.ScriptTables.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.ScriptTables.cs"),
    ),
    (
        "Runtime/FerruleScalarRegex.BinaryTables.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.BinaryTables.cs"),
    ),
    (
        "Runtime/FerruleScalarRegex.GraphemeTables.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.GraphemeTables.cs"
        ),
    ),
    (
        "Runtime/FerruleScalarRegex.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.cs"),
    ),
    (
        "Runtime/FerruleScalarRegex.BoundaryParser.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.BoundaryParser.cs"
        ),
    ),
    (
        "Runtime/FerruleScalarRegex.BoundaryCompiler.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.BoundaryCompiler.cs"
        ),
    ),
    (
        "Runtime/FerruleScalarRegex.Program.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleScalarRegex.Program.cs"),
    ),
    (
        "Runtime/FerruleFunctions.Regex.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleFunctions.Regex.cs"),
    ),
    (
        "Runtime/FerruleJoins.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleJoins.cs"),
    ),
    (
        "Runtime/FerruleGrouping.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleGrouping.cs"),
    ),
    (
        "Runtime/FerruleAggregates.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleAggregates.cs"),
    ),
    (
        "Runtime/FerruleSequences.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleSequences.cs"),
    ),
    (
        "Runtime/FerruleRecursiveFilter.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleRecursiveFilter.cs"),
    ),
    (
        "Runtime/FerrulePathHierarchy.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerrulePathHierarchy.cs"),
    ),
    (
        "Runtime/FerruleAdjacencyTree.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleAdjacencyTree.cs"),
    ),
    (
        "Runtime/ScopeContext.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.cs"),
    ),
    (
        "Runtime/ScopeContext.Iteration.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.Iteration.cs"),
    ),
    (
        "Runtime/ScopeContext.Resolution.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.Resolution.cs"),
    ),
    (
        "Runtime/ScopeContext.OwnedSources.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.OwnedSources.cs"),
    ),
    (
        "Runtime/ScopeContext.OwnedScope.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.OwnedScope.cs"),
    ),
    (
        "Runtime/ScopeContext.BasicRoots.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.BasicRoots.cs"),
    ),
    (
        "Runtime/ScopeContext.BasicScope.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.BasicScope.cs"),
    ),
    (
        "Runtime/ScopeContext.BasicCohort.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.BasicCohort.cs"),
    ),
    (
        "Runtime/ScopeContext.BasicPhases.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.BasicPhases.cs"),
    ),
    (
        "Runtime/ScopeContext.BasicJsonInputs.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.BasicJsonInputs.cs"),
    ),
    (
        "Runtime/ScopeContext.CollectionFind.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScopeContext.CollectionFind.cs"),
    ),
    (
        "Runtime/ScalarPathResolver.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/ScalarPathResolver.cs"),
    ),
    (
        "Runtime/FerruleXml.Input.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Input.cs"),
    ),
    (
        "Runtime/FerruleXml.Input.Structured.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Input.Structured.cs"),
    ),
    (
        "Runtime/FerruleXml.Input.StructuredSchema.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Input.StructuredSchema.cs"
        ),
    ),
    (
        "Runtime/FerruleXml.Input.StructuredProjection.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Input.StructuredProjection.cs"
        ),
    ),
    (
        "Runtime/FerruleXml.Boundary.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Boundary.cs"),
    ),
    (
        "Runtime/FerruleXml.Output.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Output.cs"),
    ),
    (
        "Runtime/FerruleXml.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.cs"),
    ),
    (
        "Runtime/FerruleXml.Owned.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Owned.cs"),
    ),
    (
        "Runtime/FerruleXml.Prepared.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXml.Prepared.cs"),
    ),
    (
        "Runtime/FerruleXmlTypeOrigin.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXmlTypeOrigin.cs"),
    ),
    (
        "Runtime/FerrulePrimaryRoot.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerrulePrimaryRoot.cs"),
    ),
    (
        "Runtime/FerruleXmlMixedContent.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXmlMixedContent.cs"),
    ),
    (
        "Runtime/FerruleXmlMixedContent.Owned.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleXmlMixedContent.Owned.cs"),
    ),
];

macro_rules! target_builder_body {
    () => {
        r#"[global::System.Flags]
internal enum TargetScalarDomain
{
    String = 1 << 0,
    Int64 = 1 << 1,
    Double = 1 << 2,
    Bool = 1 << 3,
}

internal static class TargetBuilder
{
    internal static global::Ferrule.Runtime.FerruleInstance Scalar(
        global::Ferrule.Runtime.FerruleValue value,
        TargetScalarDomain targetDomain) =>
        new global::Ferrule.Runtime.FerruleScalar(Adapt(value, targetDomain));

    internal static global::Ferrule.Runtime.FerruleInstance RepeatedScalar(
        global::System.Collections.Generic.IEnumerable<global::Ferrule.Runtime.FerruleValue> values,
        TargetScalarDomain targetDomain)
    {
        global::System.ArgumentNullException.ThrowIfNull(values);
        var items = new global::System.Collections.Generic.List<global::Ferrule.Runtime.FerruleInstance>();
        foreach (var sourceValue in values)
        {
            var value = Adapt(sourceValue, targetDomain);
            if (value.Kind != global::Ferrule.Runtime.FerruleValueKind.Null)
            {
                items.Add(new global::Ferrule.Runtime.FerruleScalar(value));
            }
        }

        return new global::Ferrule.Runtime.FerruleRepeated(items);
    }

    private static global::Ferrule.Runtime.FerruleValue Adapt(
        global::Ferrule.Runtime.FerruleValue value,
        TargetScalarDomain targetDomain)
    {
        var actualDomain = ValueDomain(value.Kind);
        if (actualDomain.HasValue &&
            (targetDomain & actualDomain.Value) != 0)
        {
            return value;
        }

        if ((targetDomain & TargetScalarDomain.Int64) != 0 &&
            value.Kind == global::Ferrule.Runtime.FerruleValueKind.Double)
        {
            var number = value.DoubleValue;
            if (global::System.Math.Truncate(number) == number &&
                number >= (double)long.MinValue &&
                number < -(double)long.MinValue)
            {
                return global::Ferrule.Runtime.FerruleValue.FromInt64((long)number);
            }
        }
        else if ((targetDomain & TargetScalarDomain.Double) != 0 &&
                 value.Kind == global::Ferrule.Runtime.FerruleValueKind.Int64)
        {
            var integer = value.Int64Value;
            var number = (double)integer;
            if (number >= (double)long.MinValue &&
                number < -(double)long.MinValue &&
                (long)number == integer)
            {
                return global::Ferrule.Runtime.FerruleValue.FromDouble(number);
            }
        }

        return value;
    }

    private static TargetScalarDomain? ValueDomain(
        global::Ferrule.Runtime.FerruleValueKind kind) =>
        kind switch
        {
            global::Ferrule.Runtime.FerruleValueKind.String => TargetScalarDomain.String,
            global::Ferrule.Runtime.FerruleValueKind.Int64 => TargetScalarDomain.Int64,
            global::Ferrule.Runtime.FerruleValueKind.Double => TargetScalarDomain.Double,
            global::Ferrule.Runtime.FerruleValueKind.Bool => TargetScalarDomain.Bool,
            _ => null,
        };
}
"#
    };
}

/// The target builder of the default namespace.
#[cfg(test)]
pub(crate) const TARGET_BUILDER: &str =
    concat!("namespace Ferrule.Generated;\n\n", target_builder_body!());

/// The target builder source after its namespace declaration.
pub(crate) const TARGET_BUILDER_BODY: &str = target_builder_body!();

// Optional companions are never part of the ordinary SOURCES or project file.
pub(crate) const JSON5_SOURCES: [(&str, &str); 10] = [
    (
        "Runtime/Json5/FerruleJson5Syntax.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson5Syntax.cs"),
    ),
    (
        "Runtime/Json5/FerruleJson5Syntax.Numbers.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson5Syntax.Numbers.cs"),
    ),
    (
        "Runtime/Json5/FerruleJson5Syntax.Strings.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson5Syntax.Strings.cs"),
    ),
    (
        "Runtime/Json5/Json5Identifiers.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/Json5Identifiers.cs"),
    ),
    (
        "Runtime/Json5/FerruleJson5Syntax.Errors.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson5Syntax.Errors.cs"),
    ),
    (
        "Runtime/Json5/FerruleJson5Syntax.Boundary.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson5Syntax.Boundary.cs"
        ),
    ),
    (
        "Runtime/Json5/FerruleJson5.Boundary.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson5.Boundary.cs"),
    ),
    (
        "Runtime/Json5/FerruleJson5.Boundary.Errors.cs",
        include_str!(
            "../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson5.Boundary.Errors.cs"
        ),
    ),
    (
        "Runtime/Json5/FerruleJson.Json5Codec.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson.Json5Codec.cs"),
    ),
    (
        "Runtime/Json5/FerruleJson.Json5Schema.cs",
        include_str!("../../../runtime/csharp/Ferrule.Runtime/Json5/FerruleJson.Json5Schema.cs"),
    ),
];

/// The compatibility check added with an included manifest.
pub(crate) const COMPATIBILITY_SOURCE: (&str, &str) = (
    "Runtime/FerruleCompatibility.cs",
    include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleCompatibility.cs"),
);

/// Every vendored runtime source any emitter can add, and the target builder.
pub(crate) fn vendored_sources() -> impl Iterator<Item = &'static str> {
    const OPTIONAL: [&str; 9] = [
        DYNAMIC_INPUT_DOCUMENT_OUTPUTS_SOURCE.1,
        COMPATIBILITY_SOURCE.1,
        TARGET_BUILDER_BODY,
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleCsv.cs"),
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleCsvInput.cs"),
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleCsvSource.cs"),
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleCsvAcquisition.cs"),
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerrulePrimaryDocuments.cs"),
        include_str!("../../../runtime/csharp/Ferrule.Runtime/FerruleLocalPrimaryFiles.cs"),
    ];
    SOURCES
        .iter()
        .chain(JSON5_SOURCES.iter())
        .chain(crate::x12_output::X12_SOURCES.iter())
        .map(|(_, source)| *source)
        .chain(OPTIONAL)
}
