#!/usr/bin/env python3
"""Measures run time and memory of madrguard against the goals and limits in ADR 0025.

Builds the release program with Cargo, generates ADRs, and measures the run time and
the peak memory of `madrguard check`, and how long `madrguard lsp` needs for an
analysis after a change. Prints a section for docs/quality-measurements.md on stdout;
everything else goes to stderr. The median decides. Goals and limits are read from the
table in ADR 0025.

Compare the values only with others from the same computer, and leave it idle
meanwhile.

Exit codes: 0 within all limits, also if a goal is missed; 1 a limit is exceeded;
2 error, for example a failed build or a program that crashes or hangs. Then there is
no result.

Apart from the build, which Cargo writes to its target directory as usual, changes
files only in a temporary directory (TMPDIR selects where) and removes it at the end.
Never accesses the network: if crates are missing, run `cargo fetch --locked` first.
Runs on Windows and Linux. Needs Python 3.9 or later, without further packages.
"""

import argparse
import collections
import datetime
import hashlib
import json
import os
import platform
import queue
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parent.parent
GOALS = REPOSITORY / "docs/decisions/0025-judge-changes-by-quality-goals.md"
# The rows of the table in ADR 0025. They contain the numbers of ADRs, so that a changed
# number there is an error here.
RUN_TIME = "Run time of the CLI, 200 ADRs"
MEMORY = "Memory of the CLI, 1,000 ADRs"
LANGUAGE_SERVER = "Language server, analysis after a change with 1,000 ADRs"
SMALL, LARGE = 200, 1000
# The first runs are slower: the files are not in the cache yet, and a virus scanner
# examines the new program.
WARM_UP = 3
# Few changes of the language server: in some runs with 60, the values were widely spread,
# probably because of the computer (docs/quality-measurements.md).
RUNS = {RUN_TIME: 100, MEMORY: 20, LANGUAGE_SERVER: 30}
# Everything that `cargo build` reads from the repository.
SOURCES = ["crates", "Cargo.toml", "Cargo.lock", ".cargo", "rust-toolchain",
           "rust-toolchain.toml"]
TIMEOUT = 60

Goal = collections.namedtuple("Goal", "goal limit unit")
Project = collections.namedtuple("Project", "root adrs description")


class Failure(Exception):
    """There is no result."""


def note(text):
    print(text, file=sys.stderr)


# Goals and limits


def read_goals(file):
    try:
        text = file.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as error:
        reason = getattr(error, "strerror", None) or error
        raise Failure(f"goals and limits: {file.name}: {reason}") from error
    if not re.match(r"---\n(?:.*\n)*?status: accepted\n", text):
        raise Failure(f"{file.name} is not an accepted ADR. Was it superseded?")
    goals = {}
    for name in RUNS:
        rows = re.findall(rf"^\| {re.escape(name)} \| (.*) \| (.*) \|$", text, re.MULTILINE)
        if len(rows) != 1:
            raise Failure(f"{file.name}: {len(rows)} rows '{name}' instead of one")
        goal, limit = (quantity(cell, file) for cell in rows[0])
        unit = "MB" if name == MEMORY else "ms"
        if (goal[1], limit[1]) != (unit, unit) or not 0 < goal[0] <= limit[0]:
            raise Failure(f"{file.name}: goal and limit of '{name}' do not fit: {rows[0]}")
        goals[name] = Goal(goal[0], limit[0], unit)
    return goals


def quantity(text, file):
    """'1 s' -> (1000.0, 'ms')."""
    match = re.fullmatch(r"(\d+(?:\.\d+)?) (ms|s|MB)", text)
    if not match:
        raise Failure(f"{file.name}: '{text}' is not a number with ms, s or MB")
    value, unit = float(match[1]), match[2]
    return (value * 1000, "ms") if unit == "s" else (value, unit)


# Program


def git(source, *arguments):
    try:
        result = subprocess.run(["git", "-C", str(source), *arguments], check=True,
                                stdout=subprocess.PIPE, encoding="utf-8")
    except (OSError, subprocess.CalledProcessError) as error:
        raise Failure(f"git: {error}") from error
    return result.stdout.strip()


def state(source):
    """The commit, and whether the sources of the program differ from it."""
    changed = git(source, "status", "--porcelain", "--untracked-files=all", "--", *SOURCES)
    return git(source, "rev-parse", "--short=7", "HEAD"), bool(changed)


def build(source):
    """Builds the program, so that commit and profile are known. Returns its path."""
    for name in os.environ:
        if name.startswith("CARGO_PROFILE_") or name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"):
            raise Failure(f"{name} is set and can change the build. Remove it")
    command = ["cargo", "build", "--release", "--locked", "--offline", "-p", "madrguard-cli",
               "--bin", "madrguard", "--message-format", "json-render-diagnostics"]
    note("Building the release program ...")
    try:
        result = subprocess.run(command, cwd=source, stdout=subprocess.PIPE, encoding="utf-8")
    except OSError as error:
        raise Failure(f"cargo cannot be started: {error}") from error
    if result.returncode:
        raise Failure("the build failed. If crates are missing, run `cargo fetch --locked`")
    built = None
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message["reason"] == "compiler-artifact" and message.get("executable"):
            built = message
    if built is None:
        raise Failure("cargo names no program that it has built")
    profile = built["profile"]
    if profile["opt_level"] != "3" or profile["debug_assertions"] or profile["overflow_checks"]:
        raise Failure(f"not a release build: Cargo used the profile {profile}")
    if not built["fresh"]:
        note("Waiting 10 s, so that the computer is idle after the build ...")
        time.sleep(10)
    return Path(built["executable"])


def environment(home):
    """Nothing else from the environment, such as color settings or the Git
    configuration of the user, which can ignore files."""
    kept = {name: os.environ[name] for name in ("PATH", "SYSTEMROOT", "WINDIR", "COMSPEC")
            if name in os.environ}
    for name in ("HOME", "USERPROFILE", "XDG_CONFIG_HOME", "APPDATA", "LOCALAPPDATA",
                 "TMPDIR", "TEMP", "TMP"):
        kept[name] = str(home)
    return kept


# Inputs


def adr(number, count):
    """An ADR of about 4 KB, always with the same content for the same arguments."""
    def link(distance, anchor=""):
        target = (number - 1 - distance) % count + 1
        return f"[ADR {target:04}]({target:04}-decide-topic-{target}.md{anchor})"

    options = ["Keep the current solution", f"Introduce component {number}",
               "Buy a product from a vendor"]
    # Every tenth ADR has a finding: the chosen option is not in the list.
    chosen = "Something else" if number % 10 == 0 else options[1]
    arguments = [
        "it reduces the effort for operation, which has grown with every release",
        "the team knows the technology from two earlier projects",
        "a failure of one part no longer stops the processing of all orders",
        "data has to be migrated, which takes several weeks and needs a rehearsal",
        "the interfaces to the neighboring systems stay as they are",
    ]
    lines = [
        "---", "status: accepted", f"date: 2026-{number % 12 + 1:02}-{number % 28 + 1:02}",
        "decision-makers: Team Orders, Team Platform", "---", "",
        f"# Decide Topic {number}", "",
        "## Context and Problem Statement", "",
        f"The system processes orders in {number} steps. Some of them fail when the load is high,",
        "and the reasons are hard to find, because each step writes its own log. The number of",
        f"orders grows by a third every year. After {link(1)}, the boundaries between the",
        f"parts are clear. How should step {number} be organized, so that it can be operated and",
        "changed without the others?", "",
        "## Decision Drivers", "",
        "* A single team can change and deploy the step.",
        "* Failures are noticed within a minute, with a cause that the operators understand.",
        "* The costs for operation do not grow faster than the number of orders.",
        f"* The result fits {link(7, '#decision-outcome')}.", "",
        "## Considered Options", "", *(f"* {option}" for option in options), "",
        "## Decision Outcome", "",
        f'Chosen option: "{chosen}", because {arguments[number % 5]}, and because',
        f"{arguments[(number + 1) % 5]}.", "",
        "### Consequences", "",
        f"* Good, because {arguments[0]}.",
        f"* Good, because {arguments[2]}.",
        f"* Bad, because {arguments[3]}.", "",
        "### Confirmation", "",
        "A test in the pipeline starts the step without the others and processes 1,000 orders.",
        "The review of the architecture checks once a quarter whether the boundary still holds.",
        "", "```shell", f"orders test --step {number} --count 1000", "```", "",
        "## Pros and Cons of the Options", "",
    ]
    for index, option in enumerate(options):
        lines += [f"### {option}", "",
                  f"This option affects {index + 2} teams. It was tried with the data of one month,",
                  "and the results were discussed with the operators and the product owner.", ""]
        for offset, argument in enumerate(arguments):
            kind = ("Good", "Neutral", "Bad")[(index + offset) % 3]
            lines.append(f"* {kind}, because {argument}.")
        lines.append("")
    lines += [
        "## More Information", "",
        f"* The load is described in {link(13)}.",
        f"* The teams are described in {link(31, '#consequences')}.",
        "* The decision is reviewed when the number of orders has doubled.",
    ]
    return "\n".join(lines) + "\n"


def generate(root, count):
    adrs = root / "docs" / "decisions"
    adrs.mkdir(parents=True)
    # The result must not depend on where the temporary directory is: ends the search for
    # the root and for a configuration, and overrides a .gitignore further up.
    (root / ".git").mkdir()
    (root / ".gitignore").write_bytes(b"![!.]*\n")
    (root / "madrguard.toml").write_bytes(b'[files]\ninclude = ["docs/decisions/**/*.md"]\n')
    size, links, checksum = 0, 0, hashlib.sha256()
    for number in range(1, count + 1):
        content = adr(number, count).encode()
        (adrs / f"{number:04}-decide-topic-{number}.md").write_bytes(content)
        size += len(content)
        links += content.count(b".md")
        checksum.update(content)
    description = (f"{count:,} ADRs with {size / count / 1000:.1f} KB and {links / count:g} "
                   "links to other ADRs each")
    return Project(root, adrs, (description, checksum.hexdigest()[:12]))


# Command line


if os.name == "nt":
    import ctypes
    from ctypes import wintypes

    class MemoryCounters(ctypes.Structure):
        """PROCESS_MEMORY_COUNTERS"""
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
            (name, ctypes.c_size_t) for name in (
                "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage",
                "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage",
                "PagefileUsage", "PeakPagefileUsage")]

    MEMORY_KIND = "peak working set"

    def wait(process):
        """Waits for the end. Returns exit code, time of the end and peak memory in bytes."""
        code = process.wait()
        end = time.perf_counter()
        counters = MemoryCounters(cb=ctypes.sizeof(MemoryCounters))
        query = ctypes.WinDLL("kernel32", use_last_error=True).K32GetProcessMemoryInfo
        query.argtypes = [wintypes.HANDLE, ctypes.POINTER(MemoryCounters), wintypes.DWORD]
        # The handle stays valid after the end, until Python closes it.
        if not query(int(process._handle), ctypes.byref(counters), counters.cb):
            raise Failure(f"memory: {ctypes.WinError(ctypes.get_last_error())}")
        return code, end, counters.PeakWorkingSetSize

    def least_memory():
        """The smallest peak memory that can be measured, in bytes."""
        return 0
else:
    import resource

    MEMORY_KIND = "maximum resident set size"

    def wait(process):
        """Waits for the end. Returns exit code, time of the end and peak memory in bytes."""
        # Not `process.wait(timeout)`: it polls, with pauses of up to 50 ms.
        _, status, usage = os.wait4(process.pid, 0)
        end = time.perf_counter()
        process.returncode = (-os.WTERMSIG(status) if os.WIFSIGNALED(status)
                              else os.WEXITSTATUS(status))
        return process.returncode, end, usage.ru_maxrss * 1024

    def least_memory():
        """The smallest peak memory that can be measured, in bytes. Linux counts that of this
        script as well, from which the process was started."""
        return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * 1024


class CommandLine:
    def __init__(self, program, temporary, variables):
        self.program = program
        self.environment = variables
        self.stdout, self.stderr = temporary / "stdout", temporary / "stderr"

    def run(self, project, *options):
        """Checks all ADRs. Returns time in ms, peak memory in MB and the exit code."""
        late = threading.Event()
        # Files instead of pipes, so that reading the output is not measured.
        with open(self.stdout, "wb") as stdout, open(self.stderr, "wb") as stderr:
            start = time.perf_counter()
            try:
                process = subprocess.Popen(
                    [str(self.program), "check", "docs/decisions", *options], cwd=project.root,
                    env=self.environment, stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr)
            except OSError as error:
                raise Failure(f"the program cannot be started: {error}") from error

            def stop():
                late.set()
                process.kill()

            timer = threading.Timer(TIMEOUT, stop)
            timer.start()
            try:
                code, end, memory = wait(process)
            finally:
                timer.cancel()
        if late.is_set():
            raise Failure(f"the program did not end within {TIMEOUT} s")
        # 1 means findings. Everything else is an error, a panic or a signal.
        if code not in (0, 1):
            raise Failure(f"the program failed or crashed with exit code {code}: "
                          f"{self.stderr.read_bytes()[:500]!r}")
        return (end - start) * 1000, memory / 1e6, code

    def findings(self, project, count):
        """Makes sure that the program checks all ADRs. Returns the number of findings."""
        self.run(project, "--format", "json")
        try:
            report = json.loads(self.stdout.read_bytes())
            files, found = report["documents_checked"], len(report["diagnostics"])
        except (ValueError, KeyError, TypeError) as error:
            raise Failure(f"the JSON report is not as expected: {error!r}") from error
        if files != count:
            raise Failure(f"the program checked {files} instead of {count} ADRs")
        return found

    def measure(self, name, project, what):
        note(f"{name}: {RUNS[name]} runs ...")
        runs = [self.run(project) for _ in range(WARM_UP + RUNS[name])]
        if len({code for _, _, code in runs}) != 1:
            raise Failure("the exit code is not the same in each run")
        return [run[what] for run in runs[WARM_UP:]]


# Language server


class LanguageServer:
    """A session with `madrguard lsp`."""

    def __init__(self, program, temporary, variables):
        self.log = temporary / "log"
        with open(self.log, "wb") as log:
            try:
                self.process = subprocess.Popen(
                    [str(program), "lsp"], cwd=temporary, env=variables,
                    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
            except OSError as error:
                raise Failure(f"the language server cannot be started: {error}") from error
        self.messages = queue.Queue()
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()
        self.requests = 0

    def read(self):
        """Puts every message into the queue, with the time of its arrival."""
        stream = self.process.stdout
        try:
            while True:
                length = None
                while (line := stream.readline()) not in (b"\r\n", b""):
                    name, _, value = line.partition(b":")
                    if name.lower() == b"content-length":
                        length = int(value)
                if length is None:
                    break
                content = stream.read(length)
                arrived = time.perf_counter()
                self.messages.put((arrived, json.loads(content)))
        except (ValueError, OSError) as error:
            self.messages.put((None, f"unreadable output: {error}"))
        self.messages.put((None, "it ended"))

    def send(self, method, params, request=False):
        message = {"jsonrpc": "2.0", "method": method, "params": params}
        if request:
            self.requests += 1
            message["id"] = self.requests
        content = json.dumps(message).encode()
        try:
            self.process.stdin.write(b"Content-Length: %d\r\n\r\n" % len(content) + content)
            self.process.stdin.flush()
        except OSError as error:
            raise Failure(f"language server: it does not read its input: {error}") from error

    def receive(self, wanted):
        """The next message for which `wanted` holds, with the time of its arrival."""
        deadline = time.monotonic() + TIMEOUT
        while True:
            try:
                arrived, message = self.messages.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise Failure(f"language server: no answer within {TIMEOUT} s") from None
            if arrived is None:
                raise Failure(f"language server: {message}; log: {self.log.read_bytes()[:500]!r}")
            if "error" in message:
                raise Failure(f"language server: {message['error']}")
            if wanted(message):
                return arrived, message

    def request(self, method, params):
        self.send(method, params, request=True)
        return self.receive(lambda m: "method" not in m and m.get("id") == self.requests)[1]

    def diagnostics(self, uri, version):
        def wanted(message):
            params = message.get("params") or {}
            return (message.get("method") == "textDocument/publishDiagnostics"
                    and params.get("uri") == uri and params.get("version") == version)

        arrived, message = self.receive(wanted)
        return arrived, len(message["params"]["diagnostics"])

    def stop(self):
        self.request("shutdown", None)
        self.send("exit", None)
        try:
            code = self.process.wait(TIMEOUT)
        except subprocess.TimeoutExpired:
            raise Failure("language server: it does not end") from None
        if code != 0:
            raise Failure(f"language server: exit code {code}")

    def kill(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        self.reader.join(TIMEOUT)
        self.process.stdout.close()
        try:
            self.process.stdin.close()
        except OSError:
            pass


def measure_language_server(program, temporary, variables, project):
    note(f"{LANGUAGE_SERVER}: {RUNS[LANGUAGE_SERVER]} changes ...")
    file = min(project.adrs.iterdir())
    uri, text = file.as_uri(), file.read_text(encoding="utf-8")
    server = LanguageServer(program, temporary, variables)
    try:
        server.request("initialize", {
            "processId": None, "capabilities": {},
            "workspaceFolders": [{"uri": project.root.as_uri(), "name": "project"}]})
        server.send("initialized", {})
        server.send("textDocument/didOpen", {"textDocument": {
            "uri": uri, "languageId": "markdown", "version": 1, "text": text}})
        _, before = server.diagnostics(uri, 1)
        times = []
        for version in range(2, 2 + WARM_UP + RUNS[LANGUAGE_SERVER]):
            # Every second version has a finding more, which shows that the diagnostics
            # belong to the changed text.
            more = version % 2
            changed = f"{text}\nChange {version}.\n" + "\n# A second title\n" * more
            start = time.perf_counter()
            server.send("textDocument/didChange", {
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": [{"text": changed}]})
            # The server waits for a pause in typing before it analyzes. A request for code
            # actions needs the result at once and ends the waiting.
            position = {"line": 0, "character": 0}
            server.send("textDocument/codeAction", {
                "textDocument": {"uri": uri}, "context": {"diagnostics": []},
                "range": {"start": position, "end": position}}, request=True)
            arrived, found = server.diagnostics(uri, version)
            times.append((arrived - start) * 1000)
            if (found > before) != bool(more):
                raise Failure(f"language server: {found} findings after change {version}, "
                              f"{before} before the first one")
            server.receive(lambda m: "method" not in m and m.get("id") == server.requests)
        server.stop()
        return times[WARM_UP:]
    finally:
        server.kill()


# Report


def system():
    if os.name == "nt":
        name = f"Windows {platform.release()} ({platform.version()})"
    else:
        # Of the kernel, only the number: who builds one can give it any name.
        kernel = re.match(r"[\d.]*\d", platform.release())
        name = f"Linux {kernel[0] if kernel else ''}".strip()
        try:
            text = Path("/etc/os-release").read_text(encoding="utf-8")
            match = re.search(r'^PRETTY_NAME="?([^"\n]*)', text, re.MULTILINE)
            name = f"{match[1]}, {name}" if match else name
        except OSError:
            pass
    return name


def processor():
    name = None
    if os.name == "nt":
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as key:
                name = winreg.QueryValueEx(key, "ProcessorNameString")[0]
        except OSError:
            pass
    else:
        try:
            match = re.search(r"^model name\s*:\s*(.+)$",
                              Path("/proc/cpuinfo").read_text(encoding="utf-8"), re.MULTILINE)
            name = match and match[1]
        except OSError:
            pass
    name = " ".join((name or f"unknown processor ({platform.machine()})").split())
    return f"{name}, {os.cpu_count()} logical processors"


def show(value, unit):
    return f"{value / 1000:g} s" if unit == "ms" and value >= 1000 else f"{value:g} {unit}"


def judge(median, goal):
    if median > goal.limit:
        return "**above the limit**"
    return "above the goal, within the limit" if median > goal.goal else "goal reached"


def report(program, goals, other_goals, projects, findings, results):
    commit, changed = program
    lines = [
        f"## {datetime.date.today()}, commit `{commit}`"
        + (" with uncommitted changes" if changed else ""), "",
        f"Measured with `scripts/measure-quality.py`, release build. {system()}; {processor()}.",
        "Other programs that were running: (please add)", "",
        "| Measurement | Median | Minimum to maximum | Runs | Goal | Limit | Result |",
        "|---|---|---|---|---|---|---|",
    ]
    for name, goal in goals.items():
        values = results[name]
        median = statistics.median(values)
        lines.append(
            f"| {name} | {median:.1f} {goal.unit} | {min(values):.1f} to {max(values):.1f} "
            f"{goal.unit} | {len(values)} | {show(goal.goal, goal.unit)} | "
            f"{show(goal.limit, goal.unit)} | {judge(median, goal)} |")
    lines.append("")
    if other_goals:
        lines += ["**Goals and limits are not those of ADR 0025**, but from another file.", ""]
    for name, values in results.items():
        quartiles = statistics.quantiles(values, n=4)
        if quartiles[2] - quartiles[0] > 0.25 * statistics.median(values):
            lines += [f"**{name}: large spread.** Half of the values are outside "
                      f"{quartiles[0]:.1f} to {quartiles[2]:.1f}. The computer was probably not "
                      "idle; measure again.", ""]
    if min(results[MEMORY]) * 1e6 <= least_memory():
        lines += ["**Memory: the program needs less.** The value is that of the script.", ""]
    for project, found in zip(projects, findings):
        description, checksum = project.description
        lines.append(f"* Input: {description}, none broken; {found} findings (SHA-256 {checksum}).")
    lines += [
        f"* Before the counted runs, {WARM_UP} others, so that the files are in the cache.",
        "* CLI: `madrguard check` with text output to a file; time from the start of the process "
        "to its end.",
        f"* Memory: {MEMORY_KIND}, 1 MB = 1,000,000 bytes.",
        "* Language server: from sending a change of one open ADR to its diagnostics, without the "
        "pause for which the server waits after typing.",
    ]
    return "\n".join(lines)


def measure(options, temporary):
    if os.name != "nt" and not sys.platform.startswith("linux"):
        raise Failure("only Windows and Linux are supported")
    goals = read_goals(Path(options.goals or GOALS))
    source = Path(options.source).resolve()
    before = state(source)
    built = build(source)
    if state(source) != before:
        raise Failure("the sources changed during the build")
    # A copy, so that another build cannot replace the program meanwhile.
    program = temporary / f"madrguard{built.suffix}"
    try:
        shutil.copy(built, program)
    except OSError as error:
        raise Failure(f"the program is missing: {error}") from error
    home = temporary / "home"
    home.mkdir()
    variables = environment(home)

    note("Generating the ADRs ...")
    projects = [generate(temporary / str(count), count) for count in (SMALL, LARGE)]
    small, large = projects
    command_line = CommandLine(program, temporary, variables)
    findings = [command_line.findings(small, SMALL), command_line.findings(large, LARGE)]
    results = {
        RUN_TIME: command_line.measure(RUN_TIME, small, 0),
        MEMORY: command_line.measure(MEMORY, large, 1),
        LANGUAGE_SERVER: measure_language_server(program, temporary, variables, large),
    }
    print(report(before, goals, options.goals, projects, findings, results))
    exceeded = [name for name, goal in goals.items()
                if statistics.median(results[name]) > goal.limit]
    for name in exceeded:
        note(f"Above the limit: {name}")
    return 1 if exceeded else 0


def remove(directory):
    """Windows can refuse this for a moment."""
    for attempt in range(20):
        try:
            return shutil.rmtree(directory)
        except OSError:
            if attempt == 19:
                raise
            time.sleep(0.1)


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, allow_abbrev=False,
        formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--source", metavar="DIR", default=REPOSITORY,
                        help="build and measure the madrguard repository in DIR, for example a "
                             "worktree of the last release [default: the one of this script]")
    parser.add_argument("--goals", metavar="FILE",
                        help="read goals and limits from a changed copy of ADR 0025, for example "
                             "to see that an exceeded limit is an error")
    options = parser.parse_args()

    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="backslashreplace", line_buffering=True)

    def interrupt(*_):
        raise KeyboardInterrupt

    for name in ("SIGTERM", "SIGHUP", "SIGBREAK"):
        if hasattr(signal, name):
            signal.signal(getattr(signal, name), interrupt)

    start = time.monotonic()
    # Everything unexpected is an error: Python itself would end with 1, "limit exceeded".
    code = 2
    temporary = Path(tempfile.mkdtemp(prefix="madrguard-measure-")).resolve()
    try:
        code = measure(options, temporary)
        note(f"Finished after {time.monotonic() - start:.0f} s")
    except Failure as error:
        note(f"error: {error}")
    except KeyboardInterrupt:
        note("error: interrupted")
    except Exception:  # pylint: disable=broad-except
        traceback.print_exc()
    finally:
        try:
            remove(temporary)
        except OSError as error:
            note(f"error: could not remove {temporary}: {error}")
            code = 2
    return code


if __name__ == "__main__":
    sys.exit(main())
