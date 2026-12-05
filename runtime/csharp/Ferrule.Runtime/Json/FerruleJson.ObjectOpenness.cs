namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    private static void ValidateDeclaredProperties(
        JsonSchemaNode schema,
        IReadOnlyList<JsonProperty> properties
    )
    {
        if (schema.Dynamic is not null)
        {
            return;
        }

        for (var index = 0; index < properties.Count; index++)
        {
            var property = properties[index];
            if (FindChild(schema, property.Name) is null)
            {
                throw Boundary(
                    $"JSON object '{schema.Name}' does not allow property '{property.Name}'."
                );
            }
        }
    }
}
