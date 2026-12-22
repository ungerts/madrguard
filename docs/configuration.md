# Configuration

madrguard is configured with a `madrguard.toml` file. Without `--config`, the
file is searched in the directory of the first checked path and its parents.
The search stops at the first directory that contains `.git` (a directory, or
a file for worktrees and submodules): a nested repository, such as a vendored
project or a submodule, never uses the configuration of an enclosing project.

If the given paths contain no ADR file to check (for example because
`files.include` does not match them), madrguard exits with code 2 instead of
reporting success. Pass `--allow-empty` to accept an empty set of files.
All sections and keys are optional; unknown keys, unknown rule IDs and
out-of-range values are rejected with exit code 2.

Precedence:

1. Built-in defaults
2. `madrguard.toml`
3. Command-line options (`--select` replaces `lint.select`, `--ignore` adds
   to `lint.ignore`, `--fail-on` replaces `lint.fail_on`, `--check-links`
   sets `links.network = true`)

## `[lint]`

| Key | Default | Description |
|---|---|---|
| `profile` | `"madr-4"` | Template profile. Only `madr-4` is supported. |
| `select` | `["MG"]` | Rules to enable. Selectors are IDs (`MG101`, case-insensitive), ID prefixes (`MG`, `MG3`) or names (`missing-title`). |
| `ignore` | `[]` | Rules to disable after `select`. |
| `fail_on` | `"warning"` | Minimum severity that makes `check` exit with 1. |

## `[severity]`

Maps rule IDs or names to `"error"`, `"warning"` or `"info"`.

```toml
[severity]
MG113 = "info"
missing-justification = "error"
```

## `[files]`

Which files a directory check lints. Explicitly named files are always
linted if their format is enabled.

| Key | Default | Description |
|---|---|---|
| `formats` | `["madr"]` | ADR formats to analyze: `"madr"` (`.md`, `.markdown`) and `"yadr"` (`.yaml`, `.yml`). YADR is opt-in so that other YAML files are never mistaken for ADRs. A file of a format that is not enabled is reported as unsupported (exit code 2) when named explicitly and skipped in directory walks. Organization rules treat the files of all enabled formats in a directory as one sequence. |
| `include` | `["**/*.md"]` | Project-relative globs. `*` does not cross `/`; `**` matches any depth. Patterns without `/` match file names. |
| `exclude` | `[]` | Globs of files not to lint. Excluded files still count for organization rules. |

Directory walks honor `.gitignore` and skip hidden files.

When `formats` contains `"yadr"`, `include` must contain a pattern for YAML
files (ending in `.yaml`, `.yml` or `*`); otherwise the configuration is
rejected, because a directory check would silently skip every YADR document:

```toml
[files]
formats = ["madr", "yadr"]
include = ["docs/decisions/**/*.md", "docs/decisions/**/*.yaml"]
```

## `[links]`

| Key | Default | Description |
|---|---|---|
| `network` | `false` | Validate external `http`/`https` links. |
| `timeout_seconds` | `10` | Per-request timeout (1–300). |
| `max_concurrent` | `8` | Concurrent requests (1–64). |
| `max_redirects` | `5` | Redirects to follow (0–20). |
| `max_retries` | `1` | Retries after timeouts or connection failures (0–5). |
| `allow_private_hosts` | `false` | Allow loopback, private and link-local addresses. |
| `exclude` | `[]` | URL prefixes never checked. |

## `[organization]`

| Key | Default | Description |
|---|---|---|
| `number_width` | `4` | Digits in ADR file names (1–9). |
| `start_numbers` | `[0, 1]` | Allowed numbers of the first ADR. |
| `require_contiguous_numbers` | `true` | Report numbering gaps (MG504). |
| `ignore` | `["README.md", "readme.md", "index.md", "template.md", "adr-template.md", ".*"]` | Files in ADR directories ignored by MG5xx rules. Setting this replaces the default list. |

## `[style]`

| Key | Default | Description |
|---|---|---|
| `list_marker` | `"*"` | Unordered list marker: `"*"`, `"-"`, `"+"` or `"consistent"`. |

## `[metadata]`

| Key | Default | Description |
|---|---|---|
| `max_line_length` | `80` | Maximum front matter line length in characters (20–10000). |

### `[[metadata.fields]]`

Project-specific policies for metadata fields, checked by MG208 (required
fields) and MG209 (types and values). They apply to the front matter of MADR
documents and to the `metadata` mapping of YADR documents. Each entry
describes one top-level field:

| Key | Default | Description |
|---|---|---|
| `name` | (required) | The metadata key, such as `team` or `decision-makers`. |
| `required` | `false` | Every ADR must have the field. |
| `required_when` | none | Require the field only for some ADRs; see below. Cannot be combined with `required = true`. |
| `type` | none | `"text"`, `"list"`, `"date"` (`YYYY-MM-DD`), `"integer"` or `"boolean"` (both unquoted). |
| `values` | none | Allowed values, compared exactly. |
| `pattern` | none | Regular expression ([syntax](https://docs.rs/regex/latest/regex/#syntax)) that the whole value must match. |

`values` and `pattern` apply to every item of a list. Empty values count as
missing. Fields without an entry are not restricted.

`required_when` takes `status` and `paths`. If both are given, both must
match; within a list, one match is enough. A status matches by its leading
words, ignoring case: `superseded` covers `superseded by ADR-0005`. Paths are
project-relative globs as in `files.include`.

```toml
[[metadata.fields]]
name = "team"
required = true
values = ["platform", "payments"]

[[metadata.fields]]
name = "ticket"
pattern = "[A-Z]+-[0-9]+"
required_when = { status = ["accepted"], paths = ["docs/decisions/**"] }

[severity]
missing-required-metadata = "error"
```

The severity is set per rule, not per field. Use literal strings (`'\d+'`) for
patterns with backslashes.
