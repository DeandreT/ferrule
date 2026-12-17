using Ferrule.Generated;
using Ferrule.Runtime;

AssertOutput("\"ABZ\"", "\"ABZ\"\n");
AssertOutput("\"ABZ\\r\\n\"", "\"ABZ\\r\\n\"\n");

AssertPatternFailure("\"BBZ\"", "Source");
AssertPatternFailure("\"\\uD83D\\uDE50\"", "Source");

// The input patterns admit these values; normalization must still check the target.
AssertPatternFailure("\"AX\"", "Target");
AssertPatternFailure("\"ABZ\\r\\n\\r\\n\"", "Target");
AssertPatternFailure("\"\\uD83D\\uDE00\"", "Target");
AssertPatternFailure("\"\\uD83D\\uDE4F\"", "Target");

Console.WriteLine("generated JSON patterns passed");

static void AssertOutput(string input, string expected)
{
    var actual = GeneratedMapping.ExecuteJson(input);
    if (actual != expected)
    {
        throw new Exception($"Unexpected JSON output for {input}: {actual}");
    }
}

static void AssertPatternFailure(string input, string node)
{
    try
    {
        _ = GeneratedMapping.ExecuteJson(input);
        throw new Exception($"Expected a pattern mismatch for '{node}' with {input}.");
    }
    catch (FerruleRuntimeException error)
        when (error.Error == FerruleRuntimeError.JsonBoundary
            && error.Message.Contains(
                $"JSON string '{node}' does not match its declared JSON patterns.",
                StringComparison.Ordinal
            )
        ) { }
}
