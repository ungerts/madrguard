#!/usr/bin/env bash
# PreToolUse hook of the agents in `.claude/agents`: denies commands that
# publish, change GitHub, or change the system. It prevents mistakes; it is no
# protection against a command that is disguised on purpose.
#
# Reads the JSON of the hook on stdin. It searches the text without a JSON
# parser, so it can also deny a command that only mentions one of these.
set -u

# Undo the JSON escapes that could hide where a word begins.
input=$(sed -E 's/\\\\\\n/ /g; s/\\\\/\//g; s/\\u[0-9a-fA-F]{4}/ /g; s/\\[nrt]/ ; /g; s/\\"/ /g') || exit 2

start='(^|[^A-Za-z0-9_.-])'
end='([^A-Za-z0-9_-]|$)'
options='([[:space:]]+-[^[:space:]]+([[:space:]]+[^-[:space:]][^[:space:]]*)?)*[[:space:]]+'

deny() {
  echo "Denied for this agent: $1. Report what is needed instead; the orchestrator does it." >&2
  exit 2
}

found() { grep -qE "$start$1$end" <<<"$input"; }

found "git(\.exe)?${options}(push|tag|send-pack)" && deny "git push and git tag"
found "cargo(\.exe)?([[:space:]]+\+[^[:space:]]+)?${options}(publish|yank|owner|login|install)" &&
  deny "publishing crates and installing programs"
found "(npm|wasm-pack)(\.cmd|\.exe)?${options}publish" && deny "publishing packages"
found "docker(\.exe)?${options}(push|login|system[[:space:]]+prune)" && deny "docker push and docker system prune"
found "docker(\.exe)?[[:space:]].*--privileged" && deny "privileged containers"
found "(winget|scoop|choco)(\.exe|\.cmd)?[[:space:]]+(install|uninstall|update|upgrade)" && deny "installing programs"

found "pull-request\.sh${options}(merge|clean)" && deny "merging and removing branches"

# `gh`: only commands that read.
read='(issue|pr|run|release|workflow|label)[[:space:]]+(view|list|status|diff|checks)|search[[:space:]]+[a-z]+'
rest=$(sed -E "s/$start(gh)(\.exe)?[[:space:]]+($read)$end/ /g" <<<"$input")
grep -qE "${start}gh(\.exe)?[[:space:]]+[-a-z]" <<<"$rest" && deny "gh, except for reading issues, pull requests, runs, releases and labels"

exit 0
