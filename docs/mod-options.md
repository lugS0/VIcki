# Launcher mod options (schema v1)

VIcki Launcher can display a unified **Mod options** tab inside **Mods** for any active native mod (`.dll` or `.asi`) that declares a schema v1 descriptor. The launcher never loads or executes mod binaries — it reads static metadata only, on both Windows and Linux.

Values are stored in the same per-plugin file used by [`SettingsV1`](mod-host.md#paths-and-settings):

```
<data_dir>/mod-plugins/plugin-<lowercase-filename>/settings.json
```

Each mod profile keeps its own snapshot of mod option values in `mod-profiles.json`. Switching profiles swaps the active `settings.json` files atomically, and creating a new profile resets options to their declared defaults.

## Discovery order

For each enabled, non-conflicting, non-shadowed native mod:

1. **Sidecar JSON** (checked first): `<filename>.options.json` (e.g. `my_mod.asi.options.json`), then `<stem>.options.json` (e.g. `my_mod.options.json`) in the same folder.
2. **Embedded PE section**: a read-only `.vickopt` section (exact 8-byte PE section name, up to 64 KiB) containing UTF-8 JSON with optional trailing NUL padding.

In Rust, embed the schema with `vicki_mod_api::mod_options_json!(r#"{ ... }"#)`. In C/C++, use `VICKI_MOD_OPTIONS_JSON("...")` from [`examples/vicki_mod_api.h`](examples/vicki_mod_api.h).

## Schema format

All top-level and option fields are strict (`deny_unknown_fields` semantics, no duplicate JSON keys, maximum 64 KiB).

```json
{
  "schema": 1,
  "title": "Example Mod",
  "description": "Short summary shown under the section heading.",
  "notice": "Optional banner text.",
  "noticeLevel": "warn",
  "options": [
    {
      "key": "enabled_feature",
      "type": "toggle",
      "label": "Enable feature",
      "group": "General",
      "default": true
    }
  ]
}
```

Supported option `type` values:

| Type | Stored JSON | Extra fields |
| --- | --- | --- |
| `toggle` | `true` / `false` | — |
| `select` | `"choice_value"` | `choices`: 1–64 `{ value, label, description? }` |
| `number` | JSON number | `min`, `max`, `step?`, `integer?`, `unit?` |
| `multiselect` | `["a", "b"]` | `choices`: 1–128 `{ value, label, description? }` |
| `text` | `"string"` | `maxLength?` (1–512, default 128), `placeholder?` |

Optional per-option fields: `description`, `group`, `warning`, and `dependsOn: { "key": "other_key", "equals": <scalar> }`.
