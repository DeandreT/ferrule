using System.Collections.ObjectModel;

namespace Ferrule.Runtime;

public sealed partial class ScopeContext
{
    /// <summary>
    /// Returns the flattened source items reduced by an aggregate expression.
    /// A named path starts at the nearest frame that owns its first field. An
    /// empty path instead starts at the nearest repeated or document-set frame.
    /// Missing collections produce no items.
    /// </summary>
    public IReadOnlyList<ScopeContext> AggregateItems(params string[] path) =>
        AggregateItems((IReadOnlyList<string>)path);

    public IReadOnlyList<ScopeContext> AggregateItems(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(path);

        var baseInstance = FindAggregateBase(path);
        if (baseInstance is null)
        {
            return Array.Empty<ScopeContext>();
        }

        if (TryWalkLinear(baseInstance, path, skipNullContainers: true, out var fast))
        {
            return fast;
        }

        var output = new List<ScopeContext>();
        Walk(
            baseInstance,
            path,
            0,
            new List<string>(),
            new List<FerruleInstance>(),
            new List<CollectionIdentity>(),
            output,
            skipNullContainers: true
        );
        return new ReadOnlyCollection<ScopeContext>(output);
    }

    /// <summary>
    /// Counts present repeated containers (<see cref="FerruleRepeated"/>) at <paramref name="path"/>.
    /// An empty or non-empty array contributes 1; missing or null containers contribute 0.
    /// </summary>
    public long CountPresentArrays(params string[] path) =>
        CountPresentArrays((IReadOnlyList<string>)path);

    public long CountPresentArrays(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(path);
        if (path.Count == 0)
        {
            for (var index = _frames.Count - 1; index >= 0; index--)
            {
                if (_frames[index] is FerruleRepeated)
                {
                    return 1L;
                }
            }
            return 0L;
        }

        var cursor = 0;
        var matchedFrame = false;
        FerruleInstance? activeOwner = null;
        for (var index = 0; index < _collections.Count; index++)
        {
            var identity = _collections[index];
            var collection = identity.Path;
            if (collection.Count == 0 || collection.Count >= path.Count)
            {
                continue;
            }
            if (MatchesCollectionAt(path, cursor, collection))
            {
                cursor += collection.Count;
                matchedFrame = true;
                activeOwner = identity.Item;
            }
            else if (collection.Count > cursor && MatchesCollectionAt(path, 0, collection))
            {
                cursor = collection.Count;
                matchedFrame = true;
                activeOwner = identity.Item;
            }
        }

        if (matchedFrame)
        {
            return activeOwner is null ? 0L : CountPresentArraysFrom(activeOwner, path, cursor);
        }

        var baseInstance = FindAggregateBase(path);
        return baseInstance is null ? 0L : CountPresentArraysFrom(baseInstance, path, 0);
    }

    private static bool MatchesCollectionAt(
        IReadOnlyList<string> path,
        int offset,
        IReadOnlyList<string> collection
    )
    {
        if (offset + collection.Count >= path.Count)
        {
            return false;
        }
        for (var i = 0; i < collection.Count; i++)
        {
            if (!string.Equals(path[offset + i], collection[i], StringComparison.Ordinal))
            {
                return false;
            }
        }
        return true;
    }

    private static long CountPresentArraysFrom(
        FerruleInstance current,
        IReadOnlyList<string> path,
        int pathIndex
    )
    {
        if (pathIndex == path.Count)
        {
            return current is FerruleRepeated ? 1L : 0L;
        }
        if (current is FerruleRepeated repeated)
        {
            var total = 0L;
            for (var i = 0; i < repeated.Items.Count; i++)
            {
                total += CountPresentArraysFrom(repeated.Items[i], path, pathIndex);
            }
            return total;
        }
        if (current is FerruleDocumentSet documents)
        {
            var total = 0L;
            for (var i = 0; i < documents.Documents.Count; i++)
            {
                total += CountPresentArraysFrom(documents.Documents[i].Value, path, pathIndex);
            }
            return total;
        }
        if (current is FerruleGroup && TryGetField(current, path[pathIndex], out var next))
        {
            if (pathIndex + 1 == path.Count)
            {
                return next is FerruleRepeated ? 1L : 0L;
            }
            return CountPresentArraysFrom(next, path, pathIndex + 1);
        }
        return 0L;
    }

    /// <summary>
    /// Finds the first item whose exact scalar key equals <paramref name="matches"/>
    /// and returns its exact scalar value. Collection resolution falls back from
    /// innermost to outermost source frames. Repeated ancestors are flattened
    /// left-to-right.
    /// </summary>
    public FerruleValue Lookup(
        IReadOnlyList<string> collection,
        IReadOnlyList<string> key,
        FerruleValue matches,
        IReadOnlyList<string> value
    )
    {
        ArgumentNullException.ThrowIfNull(collection);
        ArgumentNullException.ThrowIfNull(key);
        ArgumentNullException.ThrowIfNull(value);
        ValidatePath(collection);
        ValidatePath(key);
        ValidatePath(value);

        if (collection.Count == 0)
        {
            for (var frameIndex = _frames.Count - 1; frameIndex >= 0; frameIndex--)
            {
                if (_frames[frameIndex] is FerruleRepeated repeated)
                {
                    return LookupInItems(repeated.Items, key, matches, value);
                }
            }
        }
        else
        {
            for (var frameIndex = _frames.Count - 1; frameIndex >= 0; frameIndex--)
            {
                if (!TryGetField(_frames[frameIndex], collection[0], out var baseInstance))
                {
                    continue;
                }
                return TryLookupRecursive(
                    baseInstance,
                    collection,
                    1,
                    key,
                    matches,
                    value,
                    out var found
                )
                    ? found
                    : FerruleValue.Null;
            }
        }

        var display = collection.Count == 0 ? "<current>" : string.Join('/', collection);
        throw new FerruleRuntimeException(
            FerruleRuntimeError.MissingSourceField,
            $"Source collection '{display}' does not exist in the active scope context."
        );
    }

    private static FerruleValue LookupInItems(
        IReadOnlyList<FerruleInstance> items,
        IReadOnlyList<string> key,
        FerruleValue matches,
        IReadOnlyList<string> value
    )
    {
        for (var i = 0; i < items.Count; i++)
        {
            var item = items[i];
            if (TryResolveExactScalar(item, key, out var candidate) && candidate == matches)
            {
                return TryResolveExactScalar(item, value, out var result)
                    ? result
                    : FerruleValue.Null;
            }
        }
        return FerruleValue.Null;
    }

    private static bool TryLookupRecursive(
        FerruleInstance current,
        IReadOnlyList<string> path,
        int consumed,
        IReadOnlyList<string> key,
        FerruleValue matches,
        IReadOnlyList<string> value,
        out FerruleValue result
    )
    {
        if (current is FerruleRepeated repeated)
        {
            var items = repeated.Items;
            if (consumed == path.Count)
            {
                for (var i = 0; i < items.Count; i++)
                {
                    var item = items[i];
                    if (TryResolveExactScalar(item, key, out var candidate) && candidate == matches)
                    {
                        result = TryResolveExactScalar(item, value, out var resolved)
                            ? resolved
                            : FerruleValue.Null;
                        return true;
                    }
                }
                result = FerruleValue.Null;
                return false;
            }

            for (var i = 0; i < items.Count; i++)
            {
                if (TryLookupRecursive(items[i], path, consumed, key, matches, value, out result))
                {
                    return true;
                }
            }
            result = FerruleValue.Null;
            return false;
        }
        if (consumed < path.Count && TryGetField(current, path[consumed], out var next))
        {
            return TryLookupRecursive(next, path, consumed + 1, key, matches, value, out result);
        }
        result = FerruleValue.Null;
        return false;
    }

    /// <summary>
    /// Reads a scalar relative only to the terminal item selected by
    /// <see cref="AggregateItems(IReadOnlyList{string})"/>. Missing fields and
    /// structural terminal values become Null; there is no outward fallback or
    /// implicit first-item traversal through a repeated value.
    /// </summary>
    public FerruleValue AggregateCurrentScalar(params string[] path) =>
        AggregateCurrentScalar((IReadOnlyList<string>)path);

    public FerruleValue AggregateCurrentScalar(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(path);
        if (_frames.Count == 0)
        {
            return FerruleValue.Null;
        }

        var current = _frames[^1];
        for (var index = 0; index < path.Count; index++)
        {
            if (!TryGetField(current, path[index], out var next))
            {
                return FerruleValue.Null;
            }
            current = next;
        }

        return current is FerruleScalar scalar ? scalar.Value : FerruleValue.Null;
    }

    /// <summary>
    /// Resolves an unframed scalar through active collection owners first,
    /// then through source frames from innermost to outermost.
    /// </summary>
    public FerruleValue ResolveScalar(params string[] path) =>
        ResolveScalar((IReadOnlyList<string>)path);

    public FerruleValue ResolveScalar(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(path);

        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var collection = _collections[index];
            if (collection.Path.Count == 0 || !StartsWith(path, collection.Path))
            {
                continue;
            }

            var resolved = TryResolveScalar(collection.Item, path, collection.Path.Count);
            if (resolved.Found)
            {
                return resolved.Value;
            }
        }

        for (var index = _frames.Count - 1; index >= 0; index--)
        {
            var resolved = TryResolveScalar(_frames[index], path, 0);
            if (resolved.Found)
            {
                return resolved.Value;
            }
        }

        var display = path.Count == 0 ? "<current>" : string.Join('/', path);
        throw new FerruleRuntimeException(
            FerruleRuntimeError.MissingSourceField,
            $"Source scalar '{display}' does not exist in the active scope context."
        );
    }

    /// <summary>
    /// Resolves a scalar only inside the nearest active collection matching
    /// <paramref name="frame"/>, without outward fallback.
    /// </summary>
    public FerruleValue ResolveScalarInFrame(
        IReadOnlyList<string> frame,
        IReadOnlyList<string> path
    )
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(frame);
        ValidatePath(path);

        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var collection = _collections[index];
            if (!FrameMatches(frame, collection.Path))
            {
                continue;
            }

            var resolved = TryResolveScalar(collection.Item, path, 0);
            if (resolved.Found)
            {
                return resolved.Value;
            }
            break;
        }

        var fullPath = frame.Concat(path);
        throw new FerruleRuntimeException(
            FerruleRuntimeError.MissingSourceField,
            $"Framed source scalar '{string.Join('/', fullPath)}' does not exist in the active scope context."
        );
    }

    /// <summary>
    /// Reads a validated SourceField. The first matching active collection owns
    /// an absolute path even when an optional descendant is absent.
    /// Ordinary relative fields retain their existing outward broadcast lookup.
    /// </summary>
    public FerruleValue ResolveSourceField(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(path);
        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var collection = _collections[index];
            if (collection.Path.Count == 0 || !StartsWith(path, collection.Path))
            {
                continue;
            }
            var resolved = TryResolveScalar(collection.Item, path, collection.Path.Count, true);
            if (resolved.Found)
            {
                return resolved.Value;
            }
            throw new FerruleRuntimeException(
                FerruleRuntimeError.MissingSourceField,
                $"Source scalar '{string.Join('/', path)}' does not exist in the active scope context."
            );
        }

        FerruleInstance? firstOwner = null;
        FerruleInstance? firstAbsence = null;
        for (var index = _frames.Count - 1; index >= 0; index--)
        {
            var instance = _frames[index];
            var resolved = TryResolveScalar(instance, path, 0);
            if (resolved.Found)
            {
                return resolved.Value;
            }
            var candidate = instance is FerruleRepeated { Items.Count: > 0 } repeated
                ? repeated.Items[0]
                : instance;
            if (firstOwner is null && (path.Count == 0 || TryGetField(candidate, path[0], out _)))
            {
                firstOwner = instance;
            }
            if (firstAbsence is null && resolved.MissingField)
            {
                firstAbsence = instance;
            }
        }
        var selected = firstOwner ?? firstAbsence;
        if (selected is not null)
        {
            var resolved = TryResolveScalar(selected, path, 0, true);
            if (resolved.Found)
            {
                return resolved.Value;
            }
        }
        return ResolveScalar(path);
    }

    /// <summary>
    /// Reads a validated field in its exact frame. Missing groups and an
    /// intermediate Null/JsonNull yield Null; malformed values and inactive frames fail.
    /// </summary>
    public FerruleValue ResolveSourceFieldInFrame(
        IReadOnlyList<string> frame,
        IReadOnlyList<string> path
    )
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(frame);
        ValidatePath(path);
        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var collection = _collections[index];
            if (!FrameMatches(frame, collection.Path))
            {
                continue;
            }
            var resolved = TryResolveScalar(collection.Item, path, 0, true);
            if (resolved.Found)
            {
                return resolved.Value;
            }
            break;
        }
        return ResolveScalarInFrame(frame, path);
    }

    private FerruleInstance? FindAggregateBase(IReadOnlyList<string> path)
    {
        if (path.Count == 0)
        {
            for (var index = _frames.Count - 1; index >= 0; index--)
            {
                if (_frames[index] is FerruleRepeated or FerruleDocumentSet)
                {
                    return _frames[index];
                }
            }
            return null;
        }

        for (var index = _frames.Count - 1; index >= 0; index--)
        {
            if (TryGetField(_frames[index], path[0], out _))
            {
                return _frames[index];
            }
        }
        return null;
    }

    private static bool TryResolveExactScalar(
        FerruleInstance item,
        IReadOnlyList<string> path,
        out FerruleValue value
    )
    {
        var current = item;
        for (var index = 0; index < path.Count; index++)
        {
            if (!TryGetField(current, path[index], out var next))
            {
                value = FerruleValue.Null;
                return false;
            }
            current = next;
        }

        if (current is FerruleScalar scalar)
        {
            value = scalar.Value;
            return true;
        }

        value = FerruleValue.Null;
        return false;
    }

    private static ScalarResolution TryResolveScalar(
        FerruleInstance source,
        IReadOnlyList<string> path,
        int pathIndex,
        bool absenceAsNull = false,
        bool basicOnly = false
    )
    {
        var current = source;
        for (var index = pathIndex; index < path.Count; index++)
        {
            if (basicOnly)
                RequireBasicScalarTraversal(current);
            if (current is FerruleRepeated repeated)
            {
                if (repeated.Items.Count == 0)
                {
                    return ScalarResolution.Resolved(FerruleValue.Null);
                }
                current = repeated.Items[0];
                if (basicOnly)
                    RequireBasicScalarTraversal(current);
            }

            if (
                absenceAsNull
                && current
                    is FerruleScalar
                    {
                        Value.Kind: FerruleValueKind.Null or FerruleValueKind.JsonNull
                    }
            )
            {
                return ScalarResolution.Resolved(FerruleValue.Null);
            }
            if (!TryGetField(current, path[index], out var next))
            {
                if (current is FerruleGroup or FerruleDocumentSet)
                {
                    return absenceAsNull
                        ? ScalarResolution.Resolved(FerruleValue.Null)
                        : ScalarResolution.AbsentField;
                }
                return ScalarResolution.Missing;
            }
            current = next;
        }

        if (basicOnly)
            RequireBasicScalarTraversal(current);
        if (current is FerruleRepeated terminalRepeated)
        {
            if (terminalRepeated.Items.Count == 0)
            {
                return ScalarResolution.Resolved(FerruleValue.Null);
            }
            current = terminalRepeated.Items[0];
            if (basicOnly)
                RequireBasicScalarTraversal(current);
        }

        return current is FerruleScalar scalar
            ? ScalarResolution.Resolved(scalar.Value)
            : ScalarResolution.Missing;
    }

    private static bool TryResolveDynamicScalar(
        FerruleInstance source,
        IReadOnlyList<string> objectPath,
        string key,
        out FerruleValue value
    )
    {
        var current = source;
        for (var index = 0; index < objectPath.Count; index++)
        {
            if (current is FerruleRepeated repeated)
            {
                if (repeated.Items.Count == 0)
                {
                    value = FerruleValue.Null;
                    return false;
                }
                current = repeated.Items[0];
            }
            if (!TryGetField(current, objectPath[index], out var next))
            {
                value = FerruleValue.Null;
                return false;
            }
            current = next;
        }
        if (current is FerruleRepeated terminalRepeated)
        {
            if (terminalRepeated.Items.Count == 0)
            {
                value = FerruleValue.Null;
                return false;
            }
            current = terminalRepeated.Items[0];
        }

        if (TryGetField(current, key, out var field))
        {
            value = field is FerruleScalar scalar ? scalar.Value : FerruleValue.Null;
            return true;
        }
        value = FerruleValue.Null;
        return true;
    }

    private static void RequireBasicScalarTraversal(FerruleInstance current)
    {
        if (current is FerruleDocumentSet or FerruleMappedSequence)
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.UnsupportedBasicContext,
                found: current is FerruleDocumentSet
                    ? FerruleOwnedSourceInstanceKind.DocumentSet
                    : FerruleOwnedSourceInstanceKind.MappedSequence
            );
    }

    internal FerruleValue ResolveBasicSourceField(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(path);
        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var collection = _collections[index];
            if (collection.Path.Count == 0 || !StartsWith(path, collection.Path))
            {
                continue;
            }
            var resolved = TryResolveScalar(
                collection.Item,
                path,
                collection.Path.Count,
                true,
                basicOnly: true
            );
            if (resolved.Found)
            {
                return resolved.Value;
            }
            throw new FerruleRuntimeException(
                FerruleRuntimeError.MissingSourceField,
                $"Source scalar '{string.Join('/', path)}' does not exist in the active scope context."
            );
        }

        FerruleInstance? firstOwner = null;
        FerruleInstance? firstAbsence = null;
        for (var index = _frames.Count - 1; index >= 0; index--)
        {
            var instance = _frames[index];
            var resolved = TryResolveScalar(instance, path, 0, basicOnly: true);
            if (resolved.Found)
            {
                return resolved.Value;
            }
            var candidate = instance is FerruleRepeated { Items.Count: > 0 } repeated
                ? repeated.Items[0]
                : instance;
            if (firstOwner is null && (path.Count == 0 || TryGetField(candidate, path[0], out _)))
            {
                firstOwner = instance;
            }
            if (firstAbsence is null && resolved.MissingField)
            {
                firstAbsence = instance;
            }
        }
        var selected = firstOwner ?? firstAbsence;
        if (selected is not null)
        {
            var resolved = TryResolveScalar(selected, path, 0, true, basicOnly: true);
            if (resolved.Found)
            {
                return resolved.Value;
            }
        }
        return ResolveScalar(path);
    }

    /// <summary>
    /// Reads a validated field in its exact frame. Missing groups and an
    /// intermediate Null/JsonNull yield Null; malformed values and inactive frames fail.
    /// </summary>
    internal FerruleValue ResolveBasicSourceFieldInFrame(
        IReadOnlyList<string> frame,
        IReadOnlyList<string> path
    )
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(frame);
        ValidatePath(path);
        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var collection = _collections[index];
            if (!FrameMatches(frame, collection.Path))
            {
                continue;
            }
            var resolved = TryResolveScalar(collection.Item, path, 0, true, basicOnly: true);
            if (resolved.Found)
            {
                return resolved.Value;
            }
            break;
        }
        return ResolveScalarInFrame(frame, path);
    }
}
