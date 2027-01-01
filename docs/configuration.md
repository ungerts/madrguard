# Configuration

madrguard is configured with a `madrguard.toml` file. Without `--config`, the
file is searched in the directory of each checked path and its parents.
The search stops at the first directory that contains `.git` (a directory, or
a file for worktrees and submodules): a nested repository, such as a vendored
project or a submodule, never uses the configuration of an enclosing project.

One run checks one project: all paths must lead to the same configuration file
and project root. The root is the directory of the configuration file, otherwise
the nearest Git repository root, otherwise the current directory. The order of
the paths does not matter, and different spellings of a path, such as relative
paths and symbolic links, are recognized. If the paths belong to different
projects, `check` exits with code 2 before it reads any ADR and names the paths,
roots and configuration files involved. This also applies if one path contains
the other, as in `check . a` where `a` has a `madrguard.toml` of its own. Either

* run `check` separately for each project, or
* pass `--config` together with a `--root` that contains all paths. This
  configuration then applies to all paths, and their own ones are ignored.

`--config` alone makes the directory of the given file the root. `--root` alone
only replaces the root: paths with different configuration files remain an error,
while paths without any are accepted, also from several Git repositories. Paths
outside the root are always an error.

Path arguments, `--root`, `--config` and `--output` are relative to the current
directory. A relative `--stdin-filename` refers to `--root` if that is given, and
to the current directory otherwise, also with `--config` alone.

The part of a path argument or of `--stdin-filename` below the project root must
be valid UTF-8, otherwise `check` ends with exit code 2. Files with other names
that `check` finds in a directory are skipped without a message. All other paths
need not be valid UTF-8: `--output` creates a file with exactly the given name.
Messages and reports show replacement characters (`�`) for the invalid parts of
a path, such as that of the root. GitLab reports instead leave out the path of the
project within the repository if it is not valid UTF-8, and annotations for GitHub
Actions are then relative to the current directory.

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
   sets `links.network = true`, `--no-check-links` sets it to `false`; if both
   are given, the last one wins)

Ignored rules stay disabled even if they are selected, wherever the two
settings come from. If no rule remains active, for example with
`--select MG401` and `ignore = ["MG401"]`, or with `select = []`, `check` exits
with code 2 before it reads any ADR, and names the settings responsible.
`--allow-empty` does not change this. If other rules remain active, an entry of
`--select` that is cancelled completely only causes a warning on stderr, which
`--quiet` suppresses.

## Standard input without a name

Without `--stdin-filename`, the path of the document that `check -` reads is
unknown; the configuration is searched from the current directory. The content is
judged as usual. What depends on the path is skipped, not reported as a violation;
`--verbose` lists it:

* file name, number and directory (MG501 to MG505),
* targets and anchors of relative links (MG301, MG302). Links to headings of the
  document itself and links that start with `/` are checked,
* fields that `required_when.paths` may require (MG208), if they are missing.

The document is read as MADR, also if `files.formats` contains `"yadr"`. If it does
not contain `"madr"`, `check` exits with code 2. To check a YADR document, pass a name
that ends in `.yaml`. Reports show the document as `stdin.md` in the project root.
This is only a label: it does not refer to a file of that name.

## Result of a run

A *check* is one active rule applied to one document or, for the organization
rules (MG5xx), to the ADR directories. It is *applicable* if the rule supports
the document's format, is not switched off by its settings, and finds something
to judge: MG305 needs an external link, MG207 a review date, MG201 front matter.
Rules that make a statement about the whole document, such as MG109 (at most one
title), always find something to judge. A check is *skipped* if none of it can be
judged because facts are unknown.
The content of a YADR document that cannot be read is unknown. MG114 reports why,
and all other rules about the content of YADR documents are skipped for it:
MG208 and MG209 only if they have fields to check, MG305 also while link checks
are off. The values in front matter without an end or with invalid YAML are
unknown too: MG201 reports why, and MG202, MG205 to MG209 are skipped (MG208 and
MG209 only if they have fields to check), without an end also MG203 and MG204. If the
front matter is valid YAML but not a mapping, MG206 reports that, and MG207 to MG209
are skipped in the same way.

The first matching row determines the exit code of `check`:

| Case | Example | Exit code |
|---|---|---|
| Invalid invocation or configuration | `--select MG999` | 2 |
| Paths of different projects | `a` and `b`, if only `a` contains a `madrguard.toml` | 2 |
| No active rule, also with `--allow-empty` | `--select MG401 --ignore MG401` | 2 |
| The report could not be written, also with `--allow-empty` | `--output` with an existing file, but without `--force` | 2 |
| No ADR file to check | an empty directory | 2, or 0 with `--allow-empty` |
| An input could not be analyzed | a file that is not valid UTF-8 | 2 |
| A fix could not be written, whatever the findings | a read-only ADR with `--fix` | 2 |
| Findings at or above `--fail-on`, with or without skipped checks | a missing title | 1 |
| Every applicable check was skipped | a single file with `--select MG503`, or stdin without a name with `--select MG501` | 2 |
| Every applicable check was skipped, and the other rules found nothing to judge | a single file without front matter with `--select MG201,MG503` | 2 |
| Every applicable check needs the network, but link checks are off | `--select MG305` without `--check-links` or with `--no-check-links`, with an external link | 2 |
| Some checks were skipped, others performed; no findings at or above `--fail-on` | a single file, or stdin without a name, with the default rules | 0 |
| No check was applicable | `--select yadr-syntax` on a MADR document | 0 |
| All applicable checks were performed; no findings at or above `--fail-on` | | 0 |

If every applicable check was skipped, `check` names the rules and a reason on
stderr, for every output format and also with `--quiet`. The report is written
as usual, also with `--output`. `--fail-on` and `--allow-empty` do not change
this case. With other checks performed, link checks that are off are not
mentioned, because they are opt-in
([ADR 0022](decisions/0022-fail-when-every-applicable-check-was-skipped.md)).

If an ADR cannot be fixed, the others are fixed nevertheless, and the report is
written as usual. If a run with `--fix` ends with exit code 2 after it changed
an ADR or failed to, stderr names every such file, for every output format and
also with `--quiet`.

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

A class such as `[a-z]`, `[!a]` or `[[:digit:]]` matches one character, but never
`/`. Braces such as `{a,b}` can be nested up to 100 levels deep in every glob of the
configuration, also in `organization.ignore` and in `paths` of `required_when`.
A deeper glob is an invalid value. Directly after `**`, `\{` counts as well.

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
| `network` | `false` | Validate external `http`/`https` links. `--check-links` and `--no-check-links` override it for one run. |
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
documents and to the `metadata` mapping of YADR documents, where MG115 accepts
the configured fields. Each entry describes one top-level field:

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
project-relative globs as in `files.include`. If the path of a document is unknown
and decides whether a missing field is required, the check is skipped.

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

## Web service

The web service `madrguard-server` has a configuration of its own, separate from
`madrguard.toml`: a TOML file given with `--config`, environment variables, or
both. Variables take precedence. How documents are checked is part of each
request (`config`) and not configured here. See also
[Operating the web service](web-service.md).

Unknown keys and invalid values are rejected with exit code 2, as are unknown
variables that start with `MADRGUARD_SERVER_AUTH_`.

### `[server]`

The environment variables are `MADRGUARD_SERVER_` and the key in upper case,
such as `MADRGUARD_SERVER_LISTEN`.

| Key | Default | Description |
|---|---|---|
| `listen` | `"127.0.0.1:8080"` | IP address and port. |
| `public_url` | none | URL under which clients reach the service, including a path that a proxy adds. Without it, links in responses are relative to the host. |
| `max_body_bytes` | `1048576` | Maximum size of a request body (status 413). |
| `request_timeout_seconds` | `30` | Maximum duration of a request (status 503). |
| `max_concurrent_requests` | `64` | Maximum number of analysis requests in progress; more are rejected with status 503. |
| `max_concurrent_analyses` | `0` | Maximum number of analyses at the same time; `0` stands for the number of processors. |

An analysis that has started cannot be interrupted. It counts towards
`max_concurrent_analyses` until it ends, even if its request has timed out.

These limits for the configuration in a request (`config`) are fixed. Beyond
them, the status is 400 and the problem names the setting. They apply only to the
web service, not to a `madrguard.toml` that the CLI or an editor reads.

| Part of the configuration | Limit in total |
|---|---|
| `metadata.fields.pattern` | 256 patterns |
| | 32 KiB of text. Each class such as `\w`, `\d` or `\p{L}` counts as 32 bytes more. In a pattern with `(?i)`, every class, also `[a-z]`, and each operation such as `&&` counts as 128 bytes more. |
| | 32 MiB for the compiled patterns. The size of each is rounded up to a power of two, at least 4 KiB. |
| `files.include`, `files.exclude`, `organization.ignore`, `metadata.fields.required_when.paths` | 64 KiB of text |
| Comparing values and paths with patterns and globs | 4 × 10<sup>10</sup>: the length of each value, multiplied by the compiled size of the pattern; the length of each path, multiplied by the length of the globs and by 64; and 1000 for each byte of a pattern that a finding repeats |

Compiled sizes of some patterns: `[A-Z]+-[0-9]+` 4 KiB, `\d{4}-\d{2}-\d{2}`
64 KiB, `\p{Lu}[\p{L} .'-]*` 128 KiB, 500 alternative words 256 KiB, `\w{40}`
2 MiB, `[\w .-]{1,80}` 4 MiB. Repeated Unicode classes are large; `[A-Za-z0-9_]`
or `(?-u:\w)` instead of `\w` need only a small part. The last limit matters only
for large patterns: 300 documents may contain values of 30 bytes for a pattern of
4 MiB, or of 2,000 bytes for one of 64 KiB.

### `[auth]`

With this section, every operation except the specification and the health
checks requires a JWT as bearer token. Without it, the service only listens on
a loopback address, unless `--insecure-no-auth` is given. The environment
variables start with `MADRGUARD_SERVER_AUTH_`, such as
`MADRGUARD_SERVER_AUTH_ISSUER`; lists are separated by commas.

| Key | Default | Description |
|---|---|---|
| `issuer` | required | Exact value of the claim `iss`. |
| `audience` | required | Accepted value of the claim `aud`, or a list of them. |
| `jwks_url` | from discovery | URL of the issuer's keys. Without it, they are found through `<issuer>/.well-known/openid-configuration`. |
| `algorithms` | `["RS256", "ES256"]` | Accepted algorithms: `RS256`, `RS384`, `RS512`, `PS256`, `PS384`, `PS512`, `ES256`, `ES384`, `EdDSA`. |
| `leeway_seconds` | `60` | Tolerance for differing clocks in `exp` and `nbf`. |
| `scope_claim` | `"scope"` | Claim with the scopes: a list separated by spaces, or an array. Some issuers use `scp`. |
| `jwks_cache_seconds` | `900` | How long keys are used before they are fetched again. |
| `jwks_max_stale_seconds` | `3600` | How much longer they are used if the issuer cannot be reached. |
| `jwks_refresh_interval_seconds` | `30` | Minimum time between two attempts to fetch keys because of an unknown key or after a failure. |
| `jwks_timeout_seconds` | `5` | Maximum duration of a request to the issuer. |

A token must contain `exp`, `iss` and `aud`, and the scope of the operation:

| Scope | Operations |
|---|---|
| `madrguard.lint-reports.write` | `POST /lint-reports` |
| `madrguard.documents.write` | `POST /parsed-documents`, `POST /fixed-documents` |
| `madrguard.rules.read` | `GET /rules`, `GET /rules/{rule_id}` |

Keys are fetched over HTTPS only, except from the same machine, and redirects
are not followed. A key that the issuer withdraws stays valid until
`jwks_cache_seconds` have passed, or longer during an outage. A token signed
with a new key is accepted as soon as the key has been fetched, which happens
at most every `jwks_refresh_interval_seconds`. While no keys are available,
requests with a token are answered with status 503, and `/health/ready`
reports the same.

The log on standard error has one line for each request with its
`X-Flow-ID` and the client the token was issued to (`azp` or `client_id`). It
contains neither tokens nor documents.
