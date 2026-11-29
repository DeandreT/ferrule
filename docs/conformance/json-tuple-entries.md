# JSON tuple entries in a saved MFD

In a self-authored two-component design, the reference editor (2024, build
26.0.0.0) generated the same entries on source and target when expanding the
schema without any prewritten positions. Below `FileInstance/document/root/object`,
each tuple property has `type="json-property"` and one `array` child.

| Display label | Saved `entry` under `array` | Child that owns the port |
| --- | --- | --- |
| `item[0]`, `item[1]`, `item[2]` | `type="json-item"`, `name="0"`, `"1"`, `"2"` respectively | `string` or `number` |
| `item[rest]` | `type="json-item"`, `name="rest"` | `number` for the observed integer tail |

The leaf carries `outkey` on the source and `inpkey` on the target. The
referenced schema gives `number` its integer type. Ferrule maps the positional
roles to `item1`, `item2`, … and the repeating role to `rest`.

The [self-authored mapping](fixtures/json-tuple-entries/mapping.mfd) swaps two
adjacent strings in `Closed`. In `Open`, the fixed `41` stays separate from
the tail `43, 43, 47`. The reference produced the [complete expected document](fixtures/json-tuple-entries/expected.json)
before and after saving and reopening; an empty tail also stayed empty. A
wrong fixed type, wrong tail type, missing required position and overlong
tail each failed input validation in both runs.
