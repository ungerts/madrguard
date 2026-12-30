# Security policy

## Reporting a vulnerability

Please do not open a public issue or pull request. Use
[Report a vulnerability](https://github.com/ungerts/madrguard/security/advisories/new)
instead; only the maintainer can read the report.

Helpful details are the version, the command or request, the smallest input that
shows the problem, and what an attacker gains. If you are not sure whether
something is a security problem, report it privately.

madrguard is maintained by one person, so there is no guaranteed response time.

## Supported versions

madrguard has not reached version 1.0. Corrections are made only for the next
release; older versions get none.

## What counts

madrguard reads documents that can come from strangers, for example in a pull
request. Examples of security problems:

* A document, file name or configuration makes madrguard write outside the
  project, run a program or reveal the content of other files.
* A document or file name brings commands or control characters into a CI log or
  terminal.
* A request to `madrguard-server` avoids authentication, reads files or uses far
  more time or memory than its [limits](docs/web-service.md) allow. Known gaps
  are listed there.
* A published program or container image contains something other than the source
  of its release.

A wrong or missing finding about an ADR is an ordinary bug; please open an issue.
