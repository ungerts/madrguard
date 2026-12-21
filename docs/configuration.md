# Configuration

madrguard is configured with a `madrguard.toml` file. Without `--config`, the
file is searched in the directory of the first checked path and its parents.
The search stops at the first directory that contains `.git` (a directory, or
a file for worktrees and submodules): a nested repository, such as a vendored
project or a submodule, never uses the configuration of an enclosing project.

If the given paths contain no Markdown file to check (for example because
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
linted.

| Key | Default | Description |
|---|---|---|
| `include` | `["**/*.md"]` | Project-relative globs. `*` does not cross `/`; `**` matches any depth. Patterns without `/` match file names. |
| `exclude` | `[]` | Globs of files not to lint. Excluded files still count for organization rules. |

Directory walks honor `.gitignore` and skip hidden files.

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
