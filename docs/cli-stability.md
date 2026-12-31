# Stability of the command line

What scripts and CI jobs can rely on when madrguard is updated, before
version 1.0 ([ADR 0023](decisions/0023-promise-stability-per-cli-interface.md)).

| Interface | Promise |
|---|---|
| Commands, options and aliases, such as `github` for `--format github-actions` and `warn` for `--fail-on warning` | Kept, or [retired with a deprecation](#retiring-a-command-or-option) |
| [Exit codes](configuration.md#result-of-a-run) `0`, `1` and `2` | Kept; new special cases are documented |
| Keys and defaults in `madrguard.toml` | Not changed silently: the changelog names every change |
| `check` with `--format json`, `sarif` or `gitlab`, and `rules --format json` | Structure changes only as a documented [schema change](#machine-readable-output) |
| Rule IDs and names | Never reused for another rule; [retired with a deprecation](#retiring-a-rule) |
| Human-readable output, help and the output of `--verbose` | Not stable; do not parse them |
| Number of findings | [Can change with new rules](#new-rules-and-your-ci); the changelog says so |

Nothing has been decided yet for what the table does not name, such as the line
format of `--format github-actions` and `--format errorformat`.

## New rules and your CI

A new rule can make a CI run fail that passed before, although the ADRs have not
changed. Rules are enabled by [`select`](configuration.md#lint), whose default
`["MG"]` is a prefix that matches every rule, including future ones. The same
applies to shorter ranges: `MG1` also enables new rules on structure.

To avoid this, list the rules by complete ID or name, in `madrguard.toml` or with
`--select`:

```toml
[lint]
select = ["MG101", "MG102", "missing-justification"]
```

New rules then stay off until you add them. `madrguard rules` lists all rules.

This does not cover changes of a rule that you selected: a correction can make it
report more or less. Read the changelog before you update.

## Machine-readable output

* The JSON report of `check` contains `schema_version`, which is incremented on
  breaking changes.
* `rules --format json` is an array without a schema version. The changelog is
  the only place that announces a change.
* SARIF reports follow SARIF 2.1.0
  ([ADR 0014](decisions/0014-provide-sarif-output.md)), GitLab reports the Code
  Quality format ([ADR 0017](decisions/0017-provide-gitlab-code-quality-output.md)).
* The wording of messages is not part of the structure. GitLab fingerprints
  depend on it: after a change of the wording, existing findings look new once.

## Retiring a command or option

This also applies to aliases and to values of options. For contributors:

1. **Deprecate it** in a minor release. It keeps working as before, and using it
   prints a warning to stderr that names the replacement, if there is one.
   stdout and the exit code do not change.
2. **Announce it** under "Deprecated" in the changelog, and in the help and
   the documentation wherever it is mentioned.
3. **Wait** until at least one minor release with the warning has been
   published.
4. **Remove it** in a later release. List it under "Removed" in the changelog,
   with the replacement.

## Retiring a rule

No rule has been renamed or removed so far. If it happens, it follows
[ADR 0024](decisions/0024-retire-rules-in-three-steps.md):

1. The changelog and the rule reference announce the rule as deprecated for at
   least one minor release. Using its ID or name explicitly prints a warning.
2. After the removal, madrguard reports the ID or name as removed, with the release
   and the replacement, if there is one.
3. The ID and the name are never used for another rule.

If you select rules by prefix, such as the default `MG`, you do not name the rule
and get no warning. Read the changelog before you update.

For contributors, the steps are in
[Renaming or retiring a rule](../CONTRIBUTING.md#renaming-or-retiring-a-rule).
