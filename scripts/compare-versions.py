#!/usr/bin/env python3
"""Compares the behavior of two madrguard programs on the same inputs.

Runs a fixed set of invocations with both programs, one after the other, each in
a copy of the same files at the same path. Compares exit code, stdout,
stderr and all files in the working directory, byte for byte. Shows differences,
not which behavior is right.

The invocations are in scripts/compare-versions/cases.txt, which also explains
how to write a directory with further ones for --cases. In addition, the findings
and fixes in docs/decisions, and in each directory given with --adrs, are compared.

Exit codes: 0 no differences; 1 differences; 2 error, for example a program that
does not start, crashes or hangs. Then the comparison is not complete.

Changes files only in a temporary directory (TMPDIR selects where) and removes it
at the end. Needs Python 3.9 or later, without further packages.
"""

import argparse
import collections
import difflib
import functools
import hashlib
import os
import re
import shlex
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
import traceback
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parent.parent
FIXED_CASES = Path(__file__).resolve().with_suffix("")
# With real ADRs, for `{}` as their path. The date makes every review due, and the
# result independent of the current date.
ADR_CASES = """\
check {} --format errorformat --fail-on info --today 2100-01-01
check {} --format json --today 2100-01-01
check {} --fix --today 2100-01-01
"""
MAX_HANGS = 3
# Above this, copying takes long enough for a note.
MANY_FILES = 2000
# The time for a diff grows with the square of the lines, so that many are compared
# at once at most.
DIFF_LINES = 2000

Case = collections.namedtuple("Case", "name directory arguments stdin added")
Result = collections.namedtuple("Result", "code stdout stderr files problem")


class Failure(Exception):
    """The comparison cannot be done or continued."""


def copy_input(source, target):
    """Copies a directory. Of `.git`, only an empty directory: it marks the root of
    the repository. Nothing may lead out of the copy, so links are not kept."""
    target.mkdir(parents=True)
    for entry in sorted(os.scandir(source), key=lambda e: e.name):
        if entry.name == ".git":
            (target / ".git").mkdir()
        elif entry.is_file():
            shutil.copyfile(entry.path, target / entry.name)
        elif entry.is_dir(follow_symlinks=False) and not is_junction(entry):
            copy_input(entry.path, target / entry.name)
        else:
            print(f"Note: not copied, because it is a link or no file: {show(entry.path)}")


def take_input(source, target, temporary):
    """Copies a directory given by the caller, if that is possible."""
    source = Path(source).resolve()
    if temporary.is_relative_to(source):
        raise Failure(f"the temporary directory {temporary} is inside {source}, which is "
                      "to be copied there. Set TMPDIR to a directory outside")
    count = 0
    for _, directories, files in os.walk(source):
        count += len(files)
        if ".git" in directories:
            directories.remove(".git")  # Not copied either.
    if count > MANY_FILES:
        print(f"Note: {source} contains {count} files, which are copied several times. If this "
              "takes too long, pass only the directory with the ADRs.")
    copy_input(source, target)


def is_junction(entry):
    attributes = getattr(entry.stat(follow_symlinks=False), "st_file_attributes", 0)
    return bool(attributes & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400))


def remove(directory):
    """Removes a directory of ours. Windows can refuse this for a moment."""

    def make_writable(function, path, _):
        os.chmod(path, stat.S_IRWXU)
        function(path)

    for attempt in range(20):
        try:
            if directory.exists():
                shutil.rmtree(directory, onerror=make_writable)
            return
        except OSError:
            if attempt == 19:
                raise
            time.sleep(0.1)


def snapshot(directory):
    """Everything below `directory`: relative path -> (kind and mode, content)."""
    found = {".": (stat.filemode(os.lstat(directory).st_mode), b"")}
    for base, directories, files in os.walk(directory):
        for name in directories + files:
            path = os.path.join(base, name)
            mode = os.lstat(path).st_mode
            content = b""
            if stat.S_ISLNK(mode):
                content = os.fsencode(os.readlink(path))
            elif stat.S_ISREG(mode):
                with open(path, "rb") as file:
                    content = file.read()
            relative = os.path.relpath(path, directory).replace(os.sep, "/")
            found[relative] = (stat.filemode(mode), content)
    return found


def check_arguments(arguments):
    """Refuses arguments with which a program could write outside its directory.

    Strict, and the same on all systems: it does not know the options of madrguard."""
    previous, only_paths = "", False
    for argument in arguments:
        name, equals, value = argument.partition("=")
        # A document under this name is only read, from stdin.
        exempt = not only_paths and (
            name == "--stdin-filename" if equals and argument.startswith("-")
            else previous == "--stdin-filename" and not argument.startswith("-"))
        if not exempt:
            parts = [argument]
            if argument.startswith("--") and equals:
                parts.append(value)
            elif re.match(r"-[^-]", argument) and re.search(r"[/\\:]|\.\.", argument):
                raise Failure(f"'{argument}': write the value of a short option separately")
            for part in parts:
                # Windows ignores dots and spaces at the end of a name.
                if re.match(r"[/\\]|[A-Za-z]:", part) or any(
                        re.fullmatch(r"\.\.[. ]*", name) for name in re.split(r"[/\\]", part)):
                    raise Failure(f"'{argument}': only relative paths without '..' are possible, "
                                  "because a program must not write outside its directory")
        only_paths = only_paths or argument == "--"
        previous = argument


def read_cases(directory, inputs, temporary):
    """Reads `cases.txt` of a directory; copies the directories that it names."""
    file = directory / "cases.txt"
    try:
        lines = file.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError) as error:
        raise Failure(f"{file}: {error}") from error
    cases, section, copied = [], None, None
    for number, line in enumerate(lines, 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        where = f"{file}:{number}"
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1]
            source = directory / section
            if source.resolve().parent != directory.resolve() or not source.is_dir():
                raise Failure(f"{where}: no directory '{section}' next to cases.txt")
            copied = inputs / str(len(list(inputs.iterdir())))
            take_input(source, copied, temporary)
            (copied / ".git").mkdir(exist_ok=True)
            continue
        if section is None:
            raise Failure(f"{where}: a line [directory] must come first")
        try:
            arguments = shlex.split(line)
        except ValueError as error:
            raise Failure(f"{where}: {error}") from error
        try:
            check_arguments(arguments)
        except Failure as error:
            raise Failure(f"{where}: {error}") from error
        stdin = None
        if "<" in arguments:
            if arguments.index("<") != len(arguments) - 2:
                raise Failure(f"{where}: '< file' must be at the end")
            stdin = copied / arguments[-1]
            if not stdin.is_file():
                raise Failure(f"{where}: no file '{arguments[-1]}' in '{section}'")
            arguments = arguments[:-2]
        if "--check-links" in arguments or arguments[:1] == ["lsp"]:
            raise Failure(f"{where}: network access and the language server are not supported")
        if enables_network(copied) and "--no-check-links" not in arguments:
            raise Failure(f"{where}: '{section}' enables link checks; pass --no-check-links")
        name = f"[{section}] {line}"
        cases.append(Case(name, copied, arguments, stdin, directory != FIXED_CASES))
    if not cases:
        raise Failure(f"{file}: contains no invocation")
    return cases


@functools.lru_cache(maxsize=None)
def enables_network(directory):
    return any(
        re.search(rb"network[\"']?\s*=\s*true", path.read_bytes())
        for path in directory.rglob("*.toml")
        if path.is_file()
    )


def adr_cases(name, directory, path):
    cases = []
    for line in ADR_CASES.splitlines():
        arguments = [path if a == "{}" else a for a in line.split()]
        # Not always: versions before 0.5.0 do not know the option.
        if enables_network(directory):
            arguments.append("--no-check-links")
        cases.append(Case(f"[{name}] {shlex.join(arguments)}", directory, arguments, None, False))
    return cases


class Program:
    def __init__(self, label, given, temporary):
        self.label = label
        path = Path(given)
        if os.name == "nt" and not path.is_file():
            path = Path(f"{given}.exe")
        if not path.is_file():
            raise Failure(f"{label}: no such program: {given}")
        self.path = path.resolve()
        # The help shows the name of the program file. A copy with a fixed name also
        # keeps a build that finishes meanwhile from replacing the program.
        suffix = path.suffix if os.name == "nt" else ""
        self.copy = temporary / label / f"madrguard{suffix}"
        self.copy.parent.mkdir()
        shutil.copy(self.path, self.copy)
        self.content = hashlib.sha256(self.copy.read_bytes()).hexdigest()
        self.version = None


class Comparison:
    def __init__(self, temporary, timeout):
        self.work = temporary / "work"
        self.timeout = timeout
        # What the directory of the last case contained before a run, and whether `work`
        # still contains exactly this.
        self.directory, self.start, self.fresh = None, None, False
        self.stdout, self.stderr = temporary / "stdout", temporary / "stderr"
        home = temporary / "home"
        home.mkdir()
        # Nothing else from the environment: no color settings, no variables of a CI,
        # and no Git configuration of the user, which can ignore files.
        self.environment = {
            name: os.environ[name]
            for name in ("PATH", "SYSTEMROOT", "WINDIR", "COMSPEC")
            if name in os.environ
        }
        for name in ("HOME", "USERPROFILE", "XDG_CONFIG_HOME", "APPDATA", "LOCALAPPDATA",
                     "TMPDIR", "TEMP", "TMP"):
            self.environment[name] = str(home)

    def run(self, program, case):
        # Most runs change nothing: then the copy is used again, because copying takes
        # most of the time.
        if not self.fresh or self.directory != case.directory:
            remove(self.work)
            shutil.copytree(case.directory, self.work, copy_function=shutil.copyfile)
            if self.directory != case.directory:
                self.directory, self.start = case.directory, snapshot(self.work)
        self.fresh = False
        problem = None
        # Files instead of pipes, so that nothing can block or be converted.
        with open(case.stdin or os.devnull, "rb") as stdin, open(self.stdout, "wb") as stdout, \
                open(self.stderr, "wb") as stderr:
            try:
                process = subprocess.Popen(
                    [str(program.copy), *case.arguments],
                    cwd=self.work, env=self.environment,
                    stdin=stdin, stdout=stdout, stderr=stderr,
                )
            except OSError as error:
                raise Failure(f"{program.label}: cannot be started: {error}") from error
            try:
                code = process.wait(self.timeout)
            except subprocess.TimeoutExpired:
                code, problem = None, f"did not end within {self.timeout:g} s"
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
        errors = self.stderr.read_bytes()
        # A signal, the exit code of a Rust panic, or an exception of Windows.
        if code is not None and (code < 0 or code == 101 or code >= 0x80000000):
            problem = f"crashed with exit code {code}"
        elif b"panicked at" in errors:
            problem = "panicked"
        files = snapshot(self.work)
        self.fresh = files == self.start
        return Result(code, self.stdout.read_bytes(), errors, files, problem)

    def identify(self, program, empty):
        case = Case("--version", empty, ["--version"], None, False)
        result = self.run(program, case)
        match = re.match(rb"madrguard (\d\S*)\s*$", result.stdout)
        if result.problem or result.code != 0 or not match:
            what = result.problem or f"exit code {result.code}, output {result.stdout[:200]!r}"
            raise Failure(f"{program.label}: '--version' does not work like that of madrguard: {what}")
        program.version = match[1].decode("ascii", "backslashreplace")


def without_versions(results, versions, start):
    """Replaces both versions in both results, so that equal content stays equal."""
    alternatives = b"|".join(re.escape(v.encode()) for v in sorted(versions, key=len, reverse=True))
    pattern = re.compile(rb"(?<![0-9.])(?:" + alternatives + rb")(?![0-9-]|\.[0-9])")

    def replace(content):
        return pattern.sub(b"<version>", content)

    replaced = []
    for result in results:
        files = dict(result.files)
        for path, (mode, content) in result.files.items():
            # Not if a program left the file as it was and the other one changed it.
            if all(path in r.files and r.files[path] != start.get(path) for r in results):
                files[path] = (mode, replace(content))
        replaced.append(result._replace(
            stdout=replace(result.stdout), stderr=replace(result.stderr), files=files))
    return replaced


def show(text):
    """Text for a terminal: control characters and invalid UTF-8 become escapes."""
    if isinstance(text, bytes):
        text = text.decode("utf-8", "backslashreplace")
    return "".join(
        c if c.isprintable() or c == "\t" else c.encode("unicode_escape", "surrogatepass").decode()
        for c in str(text)
    )


def changed_ranges(a, b):
    """Yields the ranges (i1, i2, j1, j2) of a and b that differ, one after the other.

    Compares a limited number of lines at once, so that the time grows in proportion to
    the length. The result is correct, but for long differences not the shortest one."""
    end_a, end_b = len(a), len(b)
    while end_a and end_b and a[end_a - 1] == b[end_b - 1]:
        end_a, end_b = end_a - 1, end_b - 1
    i = j = 0
    start = None
    while i < end_a or j < end_b:
        if i < end_a and j < end_b and a[i] == b[j]:
            if start:
                yield start[0], i, start[1], j
                start = None
            i, j = i + 1, j + 1
            continue
        start = start or (i, j)
        part_a, part_b = a[i:min(i + DIFF_LINES, end_a)], b[j:min(j + DIFF_LINES, end_b)]
        blocks = difflib.SequenceMatcher(None, part_a, part_b).get_matching_blocks()[:-1]
        for block in blocks:
            yield start[0], i + block.a, start[1], j + block.b
            start = i + block.a + block.size, j + block.b + block.size
        if blocks:
            # What follows the last common lines is compared again, with more lines after it.
            i, j = start
            start = None
        else:
            i, j = i + len(part_a), j + len(part_b)
    if start:
        yield start[0], end_a, start[1], end_b


def content_diff(old, new, limit):
    """Shows how two different contents differ; stops after `limit` lines."""
    a, b = (re.findall(rb"[^\n]*\n|[^\n]+", content) for content in (old, new))
    lines = []

    def add(mark, content):
        for line in content:
            if limit and len(lines) > limit:
                return
            ended = line.endswith(b"\n")
            lines.append(mark + show(line[:-1] if ended else line))
            if not ended:
                lines.append("\\ no line end")

    shown = 0
    for i1, i2, j1, j2 in changed_ranges(a, b):
        if i1 > shown or not lines:
            lines.append(f"@@ old line {i1 + 1}, new line {j1 + 1} @@")
        add(" ", a[max(i1 - 1, shown):i1])
        add("-", a[i1:i2])
        add("+", b[j1:j2])
        add(" ", a[i2:i2 + 1])
        shown = i2 + 1
        if limit and len(lines) > limit:
            lines[limit:] = ["... INCOMPLETE: there is more, which was not examined; "
                             "--max-lines 0 shows all"]
            break
    return ["    " + line for line in lines]


def differences(old, new, limit):
    lines = []
    if old.problem != new.problem or old.code != new.code:
        lines.append(f"  exit code: old {old.problem or old.code}, new {new.problem or new.code}")
    for name in ("stdout", "stderr"):
        a, b = getattr(old, name), getattr(new, name)
        if a != b:
            lines += [f"  {name}:", *content_diff(a, b, limit)]
    for path in sorted(old.files.keys() | new.files.keys()):
        a, b = old.files.get(path), new.files.get(path)
        if a == b:
            continue
        if a is None or b is None:
            lines.append(f"  file {show(path)}: exists only after the {'new' if a is None else 'old'} program")
            continue
        lines.append(f"  file {show(path)}:")
        if a[0] != b[0]:
            lines.append(f"    mode: old {a[0]}, new {b[0]}")
        if a[1] != b[1]:
            lines += content_diff(a[1], b[1], limit)
    return lines


def compare(options, temporary):
    programs = [Program("old", options.old, temporary), Program("new", options.new, temporary)]
    old, new = programs
    if old.content == new.content and not options.allow_identical:
        raise Failure(
            "both programs have the same content, so there is nothing to compare. Was the "
            "right one built? --allow-identical compares them nevertheless")

    # The result must not depend on where the temporary directory is. An empty `.git` ends
    # the search for a configuration and a root. madrguard also applies .gitignore and
    # .ignore files of all directories above. This .gitignore overrides those further up,
    # for all names that are not hidden; a .ignore would also override those of the inputs.
    (temporary / ".git").mkdir()
    (temporary / ".gitignore").write_text("![!.]*\n", encoding="ascii")
    for directory in temporary.parents:
        if (directory / ".ignore").exists():
            raise Failure(f"{directory / '.ignore'} would hide inputs, because the temporary "
                          "directory is below it. Set TMPDIR to another directory")

    inputs = temporary / "inputs"
    inputs.mkdir()
    cases = read_cases(FIXED_CASES, inputs, temporary)
    # The files to which the ADRs of this project link.
    own = inputs / "repository"
    take_input(REPOSITORY / "docs", own / "docs", temporary)
    (own / ".git").mkdir()
    for file in [*REPOSITORY.glob("*.md"), REPOSITORY / "madrguard.toml"]:
        shutil.copyfile(file, own / file.name)
    cases += adr_cases("docs/decisions of this project", own, "docs/decisions")
    for number, given in enumerate(options.adrs):
        if not Path(given).is_dir():
            raise Failure(f"--adrs: no such directory: {given}")
        copied = inputs / f"adrs-{number}"
        take_input(given, copied, temporary)
        (copied / ".git").mkdir(exist_ok=True)
        cases += adr_cases(given, copied, ".")
    for given in options.cases:
        cases += read_cases(Path(given), inputs, temporary)

    comparison = Comparison(temporary, options.timeout)
    empty = temporary / "empty"
    empty.mkdir()
    for program in programs:
        comparison.identify(program, empty)
        print(f"{program.label}: {show(program.path)}, version {program.version}, "
              f"SHA-256 {program.content[:16]}")
    if options.ignore_version:
        print("The versions of both programs are replaced by <version> before the comparison.")

    compared = differing = problems = hangs = 0
    codes = collections.Counter()
    for case in cases:
        results = [comparison.run(program, case) for program in programs]
        compared += 1
        codes[results[1].code] += 1
        for program, result in zip(programs, results):
            if result.problem:
                problems += 1
                hangs += result.code is None
                print(f"ERROR: {show(case.name)}\n  {program.label}: {result.problem}")
        if options.ignore_version:
            results = without_versions(results, [p.version for p in programs], comparison.start)
        lines = differences(*results, options.max_lines)
        if lines:
            differing += 1
            print(f"DIFFERENT: {show(case.name)}", *lines, sep="\n")
        elif options.verbose:
            print(f"same, exit code {results[1].code}: {show(case.name)}")
        if case.added and not lines and b"try '--help'" in results[0].stderr:
            print(f"Note: both programs reject the arguments: {show(case.name)}")
        if hangs >= MAX_HANGS:
            print(f"Stopped after {hangs} runs that did not end.")
            break

    counts = ", ".join(f"{codes[c]} x {'none' if c is None else c}" for c in sorted(codes, key=str))
    print(f"{compared} of {len(cases)} invocations compared, {differing} different "
          f"(exit codes of the new program: {counts})")
    if problems or compared != len(cases):
        raise Failure(f"the comparison is not complete; runs that crashed or did not end: {problems}")
    return 1 if differing else 0


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, allow_abbrev=False,
        formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", help="program before the change")
    parser.add_argument("new", help="program after the change")
    parser.add_argument("--cases", metavar="DIR", action="append", default=[],
                        help="directory with cases.txt and the files for further invocations; "
                             "can be repeated")
    parser.add_argument("--adrs", metavar="DIR", action="append", default=[],
                        help="also compare findings and fixes in all ADRs in this directory; "
                             "can be repeated. Pass the directory with the ADRs, not a whole "
                             "project: all files in it are copied several times. Links that "
                             "lead out of it are broken for both programs")
    parser.add_argument("--allow-identical", action="store_true",
                        help="accept two programs with the same content")
    parser.add_argument("--ignore-version", action="store_true",
                        help="do not report the version in outputs, such as SARIF, as a "
                             "difference; useful for two releases")
    parser.add_argument("--max-lines", metavar="N", type=int, default=30,
                        help="lines to show for each difference, 0 for all [default: 30]")
    parser.add_argument("--timeout", metavar="SECONDS", type=float, default=30,
                        help="time for one run of a program [default: 30]")
    parser.add_argument("--verbose", action="store_true",
                        help="also list the invocations without differences")
    options = parser.parse_args()

    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="backslashreplace", line_buffering=True)

    def interrupt(*_):
        raise KeyboardInterrupt

    for name in ("SIGTERM", "SIGHUP", "SIGBREAK"):
        if hasattr(signal, name):
            signal.signal(getattr(signal, name), interrupt)

    start = time.monotonic()
    # Resolved, because Windows and macOS give paths that programs print differently.
    temporary = Path(tempfile.mkdtemp(prefix="madrguard-compare-")).resolve()
    # Everything unexpected is an error: Python itself would end with 1, "differences".
    code = 2
    try:
        code = compare(options, temporary)
        print(f"{'Differences found' if code else 'No differences'}, after "
              f"{time.monotonic() - start:.0f} s")
    except Failure as error:
        print(f"error: {error}", file=sys.stderr)
    except KeyboardInterrupt:
        print("error: interrupted", file=sys.stderr)
    except BrokenPipeError:
        # For example `| head`. Python would complain again when it ends.
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
    except Exception:  # pylint: disable=broad-except
        traceback.print_exc()
    finally:
        try:
            remove(temporary)
        except OSError as error:
            print(f"error: could not remove {temporary}: {error}", file=sys.stderr)
            code = 2
    return code


if __name__ == "__main__":
    sys.exit(main())
