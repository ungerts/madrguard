# Extracts the comments with a copyright notice or license text from source files,
# because some notices stand only there. Comments on adjacent lines belong
# together, so that a disclaimer stays with its copyright line. Only comment
# markers, one space behind them and spaces at the end of a line are removed.
#
# It does not know string literals: `//` or `/*` in a string counts as the start
# of a comment. That can add text, which is acceptable.
#
# Input: paths of source files, one per line. Writes each distinct comment to
# `<out>/<number>` and prints "<number> <number of files> <first file>".
# Usage: awk -v out=<directory> -f comments.awk. Only POSIX features, for gawk and mawk.

function add(line, in_block) {
  sub(/[ \t\r]+$/, "", line)
  if (in_block) sub(/^[ \t]*\*+ ?/, "", line)
  comment = comment line "\n"
  flat = flat " " line
}

function finish() {
  gsub(/[ \t]+/, " ", flat)
  if (tolower(flat) ~ notice) {
    sub(/^\n+/, "", comment)
    if (!(comment in number)) {
      number[comment] = ++count
      text[count] = comment
      first[count] = file
    }
    if (last[comment] != file) files[number[comment]]++
    last[comment] = file
  }
  comment = flat = ""
}

function read_line(line,    slashes, star, end) {
  # Assemblers have other comments as well; `#` can also start a directive.
  if (!block && assembly && line ~ /^[ \t]*[#;@]/ && line !~ /^[ \t]*#[ \t]*(if|el|end|def|undef|inc|err|pragma)/) {
    sub(/^[ \t]*[#;@]+ ?/, "", line)
    add(line, 0)
    return
  }
  if (!block && perl && line ~ /^[ \t]*#/) {
    sub(/^[ \t]*#+ ?/, "", line)
    add(line, 0)
    return
  }
  while (1) {
    if (block) {
      end = index(line, "*/")
      if (!end) { add(line, 1); return }
      add(substr(line, 1, end - 1), 1)
      line = substr(line, end + 2)
      block = 0
      if (line ~ /^[ \t\r]*$/) return
    }
    slashes = index(line, "//")
    star = index(line, "/*")
    if (!slashes && !star) { finish(); return } # code or an empty line
    if (slashes && (!star || slashes < star)) {
      if (substr(line, 1, slashes - 1) ~ /[^ \t]/) finish()
      line = substr(line, slashes)
      sub(/^\/\/+!? ?/, "", line)
      add(line, 0)
      return
    }
    if (substr(line, 1, star - 1) ~ /[^ \t]/) finish()
    line = substr(line, star + 2)
    if (line !~ /^\*\//) sub(/^[!*]? ?/, "", line)
    block = 1
  }
}

BEGIN {
  notice = "copyright|©|\\(c\\) *[0-9]|all rights reserved|licen[sc]ed under|permission is hereby|permission to use|redistributions? (and use|of source|in binary)|without warrant"
}

{
  file = $0
  assembly = file ~ /\.([sS]|asm)$/
  perl = file ~ /\.pl$/
  block = 0
  while ((status = (getline line < file)) > 0) read_line(line)
  if (status < 0) { print "cannot read " file > "/dev/stderr"; exit 1 }
  close(file)
  finish()
}

END {
  for (i = 1; i <= count; i++) {
    printf "%s", text[i] > (out "/" i)
    close(out "/" i)
    print i, files[i], first[i]
  }
}
