# shellcheck shell=bash
# shellcheck disable=SC2034 # used by the scripts that source this file
# The archives of a release: their names, how to check one, and the paragraph of
# the release notes that names missing ones. For `source`, not to be run.

programs=(madrguard madrguard-server)
required=(x86_64-unknown-linux-gnu x86_64-pc-windows-msvc)
best_effort=(aarch64-apple-darwin x86_64-apple-darwin)

# Sets `names` to the names of all archives of a target.
archives_of() { # <target> <tag>
  local extension=tar.gz program
  case "$1" in *-windows-*) extension=zip ;; esac
  names=()
  for program in "${programs[@]}"; do
    names+=("$program-$2-$1.$extension")
  done
}

# Prints a file of an archive, whose files are in a directory of the same name.
print_file() { # <archive> <file name>
  local name=${1##*/}
  case "$name" in
    *.zip) unzip -p "$1" "${name%.zip}/$2" ;;
    *) tar -xzOf "$1" "${name%.tar.gz}/$2" ;;
  esac
}

# An archive without LICENSE, or with other license texts, is not complete.
complete() { # <archive> <license texts>
  [ -s "$1" ] || return 1
  if [ "$(print_file "$1" LICENSE | wc -c)" -eq 0 ] \
    || ! print_file "$1" "${2##*/}" | cmp -s - "$2"; then
    echo "::warning::${1##*/} lacks LICENSE or the right ${2##*/}" >&2
    return 1
  fi
}

# add-macos-archives.sh finds the paragraph in published notes by this text and
# form. After a change here, it leaves the notes of older releases as they are.
missing_intro="> These macOS archives are missing, because their build or smoke test failed or did not finish in time:"

missing_paragraph() { # <name>...
  echo "> [!WARNING]"
  echo "$missing_intro"
  echo ">"
  # shellcheck disable=SC2016 # Markdown
  printf '> * `%s`\n' "$@"
  echo
}
