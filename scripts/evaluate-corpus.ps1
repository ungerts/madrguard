#Requires -Version 5.1
<#
.SYNOPSIS
    Reproducible black-box evaluation of the madrguard CLI against public MADR repositories.

.DESCRIPTION
    Acquires a commit-pinned corpus of public ADR repositories, runs the madrguard
    release binary in several modes and writes machine-readable results.

    Phases (run in this order with -Phase All):
      Acquire       Clone every corpus repository at its pinned commit (LF line
                    endings as committed, sparse checkout without .github/.claude).
      Environment   Record tool, compiler, OS and rule-registry information.
      Run           Mode A (one invocation per document), Mode B (one invocation per
                    ADR directory in all output formats) and Mode C (output checks).
      Profiles      Mode D: rule selection, exclusions, severities, configuration errors.
      Determinism   Mode E: repeated identical runs, LF versus CRLF checkouts.
      Performance   Startup, per-document and per-directory timings, peak working set.
      Mutations     Controlled mutations of real documents and synthetic stress inputs.
      Differential  madrlint 1.1.0 (official jar, Java 25) against madrguard.
      Regressions   Fixtures for known madrlint problems (reports\corpus-evaluation\regression-fixtures).
      Summary       Aggregate everything into the report directory.

    Downloaded repositories are untrusted data: nothing from them is executed, and
    they are never modified (mutations are fed through stdin or written to copies).
    No phase accesses the network except Acquire and Differential (tool download),
    and madrguard's external link check (--check-links) is never enabled.

    The CRLF comparison in the Determinism phase uses an optional second checkout
    in <WorkDir>\repositories-crlf (same commits, cloned with core.autocrlf=true).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\evaluate-corpus.ps1 -Java C:\jdk-25\bin\java.exe

.EXAMPLE
    powershell -File scripts\evaluate-corpus.ps1 -Phase Run,Summary -SkipBuild
#>
[CmdletBinding()]
param(
    # One or more of: All, Acquire, Environment, Run, Profiles, Determinism,
    # Performance, Mutations, Differential, Regressions, Summary (comma-separated with -File).
    [string[]]$Phase = @('All'),
    [string]$WorkDir,
    [string]$ReportDir,
    [int]$TimeoutSeconds = 60,
    [int]$Repetitions = 3,
    # java.exe of Java 25 or newer (required by madrlint 1.1.0).
    [string]$Java = $env:MADRLINT_JAVA,
    [switch]$SkipBuild
)

# Version 1: uninitialized variables are errors. Stricter versions would reject
# PowerShell's intrinsic .Count on unrolled single results.
Set-StrictMode -Version 1
$ErrorActionPreference = 'Stop'
# Invariant culture: CSV numbers use '.' as the decimal separator on every
# system, and [double] casts of those values read them back correctly.
[System.Threading.Thread]::CurrentThread.CurrentCulture = [System.Globalization.CultureInfo]::InvariantCulture
[System.Globalization.CultureInfo]::DefaultThreadCurrentCulture = [System.Globalization.CultureInfo]::InvariantCulture

$PhaseNames = @('All', 'Acquire', 'Environment', 'Run', 'Profiles', 'Determinism', 'Performance', 'Mutations', 'Differential', 'Regressions', 'Summary')
$Phase = @($Phase | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($p in $Phase) { if ($PhaseNames -notcontains $p) { throw "unknown phase '$p'; expected one of $($PhaseNames -join ', ')" } }

$RepoRoot = Split-Path -Parent $PSScriptRoot
if (-not $WorkDir) { $WorkDir = Join-Path $RepoRoot 'target\corpus-evaluation' }
if (-not $ReportDir) { $ReportDir = Join-Path $RepoRoot 'reports\corpus-evaluation' }
$Exe = Join-Path $RepoRoot 'target\release\madrguard.exe'
$ReposDir = Join-Path $WorkDir 'repositories'
$CrlfReposDir = Join-Path $WorkDir 'repositories-crlf'
$ResultsDir = Join-Path $WorkDir 'results'
$MutationsDir = Join-Path $WorkDir 'mutations'
$LogsDir = Join-Path $WorkDir 'logs'
$ManifestsDir = Join-Path $WorkDir 'manifests'
$ToolsDir = Join-Path $WorkDir 'tools'
$DefaultConfig = Join-Path $ManifestsDir 'default.toml'
$Utf8 = New-Object System.Text.UTF8Encoding($false)
# Redirected stdin is a StreamWriter in Console.InputEncoding; with a UTF-8
# console it writes a BOM preamble before our bytes. Use UTF-8 without BOM.
try { [Console]::InputEncoding = $Utf8 } catch { Write-Warning "cannot set Console.InputEncoding: $_" }

$MadrlintVersion = 'v1.1.0'
$MadrlintJarSha256 = '9e47feff43008c83798508ca5bdd9ae39d802cb106950ae5a83ee627d94f0683'

# --------------------------------------------------------------------------
# Corpus definition (pinned)
# role: real-world = genuine ADRs of a project; fixtures = linter test samples.
# nonAdr: files in the ADR directory that are not decision records.
# fixtures: intentionally invalid samples.
# --------------------------------------------------------------------------
$Corpora = @(
    [ordered]@{ id = 'JabRef_jabref'; url = 'https://github.com/JabRef/jabref'; ref = 'main'
        sha = '5600665c5add54daea925287dbf88b90b477d083'; adrDir = 'docs/decisions'; license = 'MIT'
        role = 'real-world'; primary = $true; nonAdr = @('index.md', 'adr-template.md'); fixtures = @()
        madr = 'MADR 3/4 (front matter, "Chosen option")' }
    [ordered]@{ id = 'adr_madr'; url = 'https://github.com/adr/madr'; ref = 'develop'
        sha = '0aeec91ad7d208ecc1e8244b4d8b73ee11aeb26d'; adrDir = 'docs/decisions'; license = 'MIT OR CC0-1.0'
        role = 'real-world'; primary = $false; nonAdr = @('index.md', 'adr-template.md'); fixtures = @()
        madr = 'MADR 4 (reference project)' }
    [ordered]@{ id = 'adr_madrlint'; url = 'https://github.com/adr/madrlint'; ref = 'main'
        sha = 'deb2451371fa60f9b9a7cff767785bb917d28996'; adrDir = 'madr-samples'; license = 'MIT'
        role = 'fixtures'; primary = $false; nonAdr = @(); fixtures = @('0-s-a.md', '0000-random-ass.md')
        madr = 'madrlint samples (copies of MADR ADRs plus invalid fixtures)' }
    [ordered]@{ id = 'microsoft_semantic-kernel'; url = 'https://github.com/microsoft/semantic-kernel'; ref = 'main'
        sha = 'f63e0ed87184485933684c2178660f161731f73e'; adrDir = 'docs/decisions'; license = 'MIT'
        role = 'real-world'; primary = $false; nonAdr = @('README.md', 'adr-template.md', 'adr-short-template.md'); fixtures = @()
        madr = 'MADR 3 derivative (loosely followed)' }
    [ordered]@{ id = 'Sylius_Sylius'; url = 'https://github.com/Sylius/Sylius'; ref = '2.3'
        sha = '59f48eda11c0f05ebcb7eae01416fe89ded556b3'; adrDir = 'adr'; license = 'MIT'
        role = 'real-world'; primary = $false; nonAdr = @('_readme.md', '_template.md'); fixtures = @()
        madr = 'MADR 2 derivative, date-based file names' }
    [ordered]@{ id = 'winery_winery'; url = 'https://github.com/winery/winery'; ref = 'main'
        sha = 'f0a77f72e88b7789d4c11968639b71a340b04c3a'; adrDir = 'docs/adr'; license = 'Apache-2.0'
        role = 'real-world'; primary = $false; nonAdr = @('index.md', 'template.md'); fixtures = @()
        madr = 'MADR 1.x/2.x (Considered Alternatives, Chosen Alternative)' }
    [ordered]@{ id = 'operate-first_blueprint'; url = 'https://github.com/operate-first/blueprint'; ref = 'main'
        sha = 'fd0131b25f76d838e203b7dcc9d87bd810e13227'; adrDir = 'adr'; license = 'GPL-3.0'
        role = 'real-world'; primary = $false; nonAdr = @('template.md'); fixtures = @()
        madr = 'MADR 2' }
    [ordered]@{ id = 'mozilla_application-services'; url = 'https://github.com/mozilla/application-services'; ref = 'main'
        sha = 'adaa20c7c1af91a030a8847f08dde9c98398256f'; adrDir = 'docs/adr'; license = 'MPL-2.0'
        role = 'real-world'; primary = $false; nonAdr = @('README.md', 'template.md'); fixtures = @()
        madr = 'MADR 2' }
    [ordered]@{ id = 'mozilla_uniffi-rs'; url = 'https://github.com/mozilla/uniffi-rs'; ref = 'main'
        sha = '2e66b4d8e031838acb67b9b3f0c60dab97d9055f'; adrDir = 'docs/adr'; license = 'MPL-2.0'
        role = 'real-world'; primary = $false; nonAdr = @('README.md', 'template.md'); fixtures = @()
        madr = 'MADR 2' }
    [ordered]@{ id = 'openshift_lvm-operator'; url = 'https://github.com/openshift/lvm-operator'; ref = 'main'
        sha = '97902da568481d49b8b0cd879730917d98beaea8'; adrDir = 'docs/decisions'; license = 'Apache-2.0'
        role = 'real-world'; primary = $false; nonAdr = @('index.md', 'adr-template.md'); fixtures = @()
        madr = 'MADR 4' }
    [ordered]@{ id = 'json-schema-org_json-schema-spec'; url = 'https://github.com/json-schema-org/json-schema-spec'; ref = 'main'
        sha = 'f9686d09df51c73819a7335f433f84208bba17d5'; adrDir = 'adr'; license = 'BSD-3-Clause'
        role = 'real-world'; primary = $false; nonAdr = @('README.md', 'template.md'); fixtures = @()
        madr = 'MADR 3, date-based file names' }
)

# --------------------------------------------------------------------------
# Helpers
# --------------------------------------------------------------------------
function Write-Step([string]$Message) { Write-Host "==> $Message" -ForegroundColor Cyan }

function New-Dir([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { New-Item -ItemType Directory -Path $Path -Force | Out-Null }
}

function Write-Text([string]$Path, [string]$Text) {
    New-Dir (Split-Path -Parent $Path)
    [System.IO.File]::WriteAllText($Path, $Text, $Utf8)
}

function Write-Json([string]$Path, $Object) {
    Write-Text $Path ($Object | ConvertTo-Json -Depth 20)
}

function Write-Csv([string]$Path, $Rows) {
    New-Dir (Split-Path -Parent $Path)
    $lines = @($Rows | ConvertTo-Csv -NoTypeInformation)
    [System.IO.File]::WriteAllLines($Path, [string[]]$lines, $Utf8)
}

if ($PSVersionTable.PSVersion.Major -lt 6) { Add-Type -AssemblyName System.Web.Extensions }
function ConvertFrom-JsonText([string]$Text) {
    if ($PSVersionTable.PSVersion.Major -ge 6) { return ($Text | ConvertFrom-Json -AsHashtable -Depth 100) }
    $serializer = New-Object System.Web.Script.Serialization.JavaScriptSerializer
    $serializer.MaxJsonLength = [int]::MaxValue
    $serializer.RecursionLimit = 1000
    return , $serializer.DeserializeObject($Text)
}

function Get-Val($Dict, [string]$Key) {
    if ($null -ne $Dict -and $Dict.ContainsKey($Key)) { return $Dict[$Key] }
    return $null
}

function Get-Sha256Text([string]$Text) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $bytes = $sha.ComputeHash($Utf8.GetBytes($Text))
    return ([System.BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant()
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MgPsapi {
    [StructLayout(LayoutKind.Sequential)]
    public struct PMC {
        public uint cb; public uint PageFaultCount;
        public UIntPtr PeakWorkingSetSize; public UIntPtr WorkingSetSize;
        public UIntPtr QuotaPeakPagedPoolUsage; public UIntPtr QuotaPagedPoolUsage;
        public UIntPtr QuotaPeakNonPagedPoolUsage; public UIntPtr QuotaNonPagedPoolUsage;
        public UIntPtr PagefileUsage; public UIntPtr PeakPagefileUsage;
    }
    [DllImport("psapi.dll", SetLastError = true)]
    static extern bool GetProcessMemoryInfo(IntPtr h, out PMC c, uint size);
    public static long PeakWorkingSet(IntPtr h) {
        PMC c;
        uint size = (uint)Marshal.SizeOf(typeof(PMC));
        if (!GetProcessMemoryInfo(h, out c, size)) return -1;
        return (long)c.PeakWorkingSetSize.ToUInt64();
    }
}
'@

function ConvertTo-ArgString([string[]]$Arguments) {
    ($Arguments | ForEach-Object {
            if ($_ -eq '') { '""' }
            elseif ($_ -match '[\s"]') { '"' + ($_ -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1') + '"' }
            else { $_ }
        }) -join ' '
}

# Runs a process with a timeout; returns exit code, output, duration and the
# exact peak working set (read through the process handle after exit).
function Invoke-Tool {
    param(
        [string]$FilePath,
        [string[]]$Arguments,
        [string]$WorkingDirectory = $WorkDir,
        [byte[]]$StdinBytes = $null,
        [int]$Timeout = $TimeoutSeconds
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = ConvertTo-ArgString $Arguments
    $psi.WorkingDirectory = $WorkingDirectory
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = $true
    $psi.StandardOutputEncoding = $Utf8
    $psi.StandardErrorEncoding = $Utf8
    $psi.CreateNoWindow = $true
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $p = [System.Diagnostics.Process]::Start($psi)
    $handle = $p.Handle
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    if ($null -ne $StdinBytes) {
        try { $p.StandardInput.BaseStream.Write($StdinBytes, 0, $StdinBytes.Length) } catch { }
    }
    try { $p.StandardInput.Close() } catch { }
    $timedOut = -not $p.WaitForExit($Timeout * 1000)
    if ($timedOut) { try { $p.Kill() } catch { } }
    $p.WaitForExit()
    $sw.Stop()
    $peak = [MgPsapi]::PeakWorkingSet($handle)
    $result = [pscustomobject]@{
        ExitCode   = $(if ($timedOut) { -1 } else { $p.ExitCode })
        Stdout     = $outTask.Result
        Stderr     = $errTask.Result
        DurationMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
        TimedOut   = $timedOut
        PeakWorkingSetBytes = $peak
    }
    $p.Dispose()
    return $result
}

function Invoke-Madrguard {
    param([string[]]$Arguments, [byte[]]$StdinBytes = $null, [string]$WorkingDirectory = $WorkDir)
    Invoke-Tool -FilePath $Exe -Arguments $Arguments -StdinBytes $StdinBytes -WorkingDirectory $WorkingDirectory
}

function Get-RepoPath($Corpus) { Join-Path $ReposDir $Corpus.id }

function Get-AdrFiles($Corpus, [string]$Root = $null) {
    if (-not $Root) { $Root = Get-RepoPath $Corpus }
    $dir = Join-Path $Root ($Corpus.adrDir -replace '/', '\')
    Get-ChildItem -LiteralPath $dir -Filter '*.md' -File | Sort-Object Name | ForEach-Object {
        $class = 'adr'
        if ($Corpus.nonAdr -contains $_.Name) { $class = 'non-adr' }
        elseif ($Corpus.fixtures -contains $_.Name) { $class = 'fixture' }
        elseif ($Corpus.role -eq 'fixtures') { $class = 'sample' }
        [pscustomobject]@{ Name = $_.Name; FullName = $_.FullName; Rel = "$($Corpus.adrDir)/$($_.Name)"; Class = $class }
    }
}

function Get-Diagnostics($Report) {
    $d = Get-Val $Report 'diagnostics'
    if ($null -eq $d) { return @() }
    return @($d)
}

function Get-DiagKey($Diag, [switch]$WithLocation) {
    $loc = Get-Val $Diag 'location'
    $start = Get-Val $loc 'start'
    $key = "$(Get-Val $Diag 'rule_id')|$(Get-Val $loc 'path')|$(Get-Val $Diag 'message')"
    if ($WithLocation -and $null -ne $start) { $key += "|$(Get-Val $start 'line'):$(Get-Val $start 'column')" }
    return $key
}

function Get-ExpectedExit($Report) {
    $summary = Get-Val $Report 'summary'
    if ((Get-Val $summary 'failures') -gt 0) { return 2 }
    $failOn = Get-Val $summary 'fail_on'
    $n = 0
    foreach ($d in (Get-Diagnostics $Report)) {
        $s = Get-Val $d 'severity'
        if ($failOn -eq 'info') { $n++ }
        elseif ($failOn -eq 'warning' -and ($s -eq 'warning' -or $s -eq 'error')) { $n++ }
        elseif ($failOn -eq 'error' -and $s -eq 'error') { $n++ }
    }
    if ($n -gt 0) { return 1 } else { return 0 }
}

$script:FileCache = @{}
function Get-FileInfoCached([string]$Path) {
    if ($script:FileCache.ContainsKey($Path)) { return $script:FileCache[$Path] }
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $starts = New-Object System.Collections.Generic.List[int]
    $starts.Add(0)
    for ($i = 0; $i -lt $bytes.Length; $i++) { if ($bytes[$i] -eq 10) { $starts.Add($i + 1) } }
    $info = [pscustomobject]@{ Bytes = $bytes; LineStarts = $starts }
    $script:FileCache[$Path] = $info
    return $info
}

# Validates a diagnostic location against the file bytes. Returns a problem
# description (or $null) and the column unit that matched.
function Test-Location($Diag, [string]$Root) {
    $loc = Get-Val $Diag 'location'
    $path = Get-Val $loc 'path'
    if (-not $path) { return [pscustomobject]@{ Problem = 'no path'; Unit = '' } }
    $full = Join-Path $Root ($path -replace '/', '\')
    if (-not (Test-Path -LiteralPath $full)) { return [pscustomobject]@{ Problem = "path does not exist: $path"; Unit = '' } }
    $span = Get-Val $loc 'span'
    if ($null -eq $span) { return [pscustomobject]@{ Problem = $null; Unit = 'file-level' } }
    $info = Get-FileInfoCached $full
    $s = [int](Get-Val $span 'start'); $e = [int](Get-Val $span 'end')
    if ($s -lt 0 -or $e -lt $s -or $e -gt $info.Bytes.Length) { return [pscustomobject]@{ Problem = "span $s..$e outside file of $($info.Bytes.Length) bytes"; Unit = '' } }
    foreach ($o in @($s, $e)) {
        if ($o -lt $info.Bytes.Length -and ($info.Bytes[$o] -band 0xC0) -eq 0x80) { return [pscustomobject]@{ Problem = "span offset $o inside a UTF-8 sequence"; Unit = '' } }
    }
    $start = Get-Val $loc 'start'; $end = Get-Val $loc 'end'
    $problems = @(); $unit = ''
    foreach ($pair in @(@($s, $start, 'start'), @($e, $end, 'end'))) {
        $off = $pair[0]; $lc = $pair[1]
        if ($null -eq $lc) { continue }
        $idx = $info.LineStarts.BinarySearch($off)
        if ($idx -lt 0) { $idx = (-bnot $idx) - 1 }
        $line = $idx + 1
        $ls = $info.LineStarts[$idx]
        $colBytes = $off - $ls + 1
        $colChars = $Utf8.GetCharCount($info.Bytes, $ls, $off - $ls) + 1
        $gotLine = [int](Get-Val $lc 'line'); $gotCol = [int](Get-Val $lc 'column')
        # An end offset directly after a newline may be reported at the end of the previous line.
        if ($pair[2] -eq 'end' -and $gotLine -eq $line - 1 -and $off -eq $ls) { continue }
        if ($gotLine -ne $line) { $problems += "$($pair[2]) line $gotLine, expected $line" ; continue }
        if ($gotCol -eq $colChars) { if ($unit -eq '') { $unit = 'chars' } }
        elseif ($gotCol -eq $colBytes) { $unit = 'bytes' }
        else { $problems += "$($pair[2]) column $gotCol, expected $colChars (chars) or $colBytes (bytes)" }
    }
    $problem = $null
    if ($problems.Count -gt 0) { $problem = $problems -join '; ' }
    return [pscustomobject]@{ Problem = $problem; Unit = $unit }
}

function Get-Percentile([double[]]$Values, [double]$P) {
    if ($Values.Count -eq 0) { return $null }
    $sorted = @($Values | Sort-Object)
    $rank = [math]::Ceiling($P / 100 * $sorted.Count) - 1
    if ($rank -lt 0) { $rank = 0 }
    return [math]::Round([double]$sorted[$rank], 2)
}

function Get-Stats([double[]]$Values) {
    if ($Values.Count -eq 0) { return [ordered]@{ count = 0 } }
    [ordered]@{
        count  = $Values.Count
        min_ms = [math]::Round(($Values | Measure-Object -Minimum).Minimum, 2)
        median_ms = Get-Percentile $Values 50
        p95_ms = Get-Percentile $Values 95
        max_ms = [math]::Round(($Values | Measure-Object -Maximum).Maximum, 2)
        mean_ms = [math]::Round(($Values | Measure-Object -Average).Average, 2)
    }
}

function Invoke-Git([string[]]$Arguments, [string]$Dir) {
    $all = @('-c', 'core.autocrlf=false', '-c', 'core.eol=lf', '-c', 'core.hooksPath=NUL', '-c', 'core.longpaths=true', '-c', 'advice.detachedHead=false') + $Arguments
    $r = Invoke-Tool -FilePath 'git' -Arguments $all -WorkingDirectory $Dir -Timeout 1800
    if ($r.ExitCode -ne 0) { throw "git $($Arguments -join ' ') failed in ${Dir}: $($r.Stderr)" }
    return $r.Stdout.Trim()
}

# --------------------------------------------------------------------------
# Phase: Acquire
# --------------------------------------------------------------------------
function Invoke-Acquire {
    Write-Step 'Acquire pinned corpus repositories'
    New-Dir $ReposDir; New-Dir $ManifestsDir
    $env:GIT_LFS_SKIP_SMUDGE = '1'
    $manifest = @()
    foreach ($c in $Corpora) {
        $dir = Get-RepoPath $c
        $head = $null
        if (Test-Path -LiteralPath (Join-Path $dir '.git')) {
            try { $head = Invoke-Git @('rev-parse', 'HEAD') $dir } catch { $head = $null }
        }
        if ($head -ne $c.sha) {
            if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
            New-Dir $dir
            Write-Host "    clone $($c.url) @ $($c.sha)"
            Invoke-Git @('init', '-q') $dir | Out-Null
            Invoke-Git @('remote', 'add', 'origin', "$($c.url).git") $dir | Out-Null
            Invoke-Git @('fetch', '-q', '--depth', '1', '--filter=blob:none', 'origin', $c.sha) $dir | Out-Null
            # .github and .claude are excluded: they are irrelevant for ADR linting and
            # writing into them is blocked in some sandboxed environments.
            Invoke-Git @('sparse-checkout', 'set', '--no-cone', '/*', '!/.github/', '!/.claude/', '!/.vscode/', '!/.devcontainer/') $dir | Out-Null
            Invoke-Git @('checkout', '-q', $c.sha) $dir | Out-Null
            $head = Invoke-Git @('rev-parse', 'HEAD') $dir
        }
        $files = @(Get-AdrFiles $c)
        $dirty = Invoke-Git @('status', '--porcelain') $dir
        $commitDate = Invoke-Git @('log', '-1', '--format=%cI') $dir
        $manifest += [ordered]@{
            id = $c.id; repository = $c.url; branch = $c.ref; commit = $head; commit_date = $commitDate
            retrieved = (Get-Date).ToString('yyyy-MM-dd'); adr_directory = $c.adrDir; license = $c.license
            role = $c.role; primary = $c.primary; madr_variant = $c.madr
            markdown_files = $files.Count
            genuine_adrs = @($files | Where-Object { $_.Class -eq 'adr' }).Count
            excluded_non_adr = @($files | Where-Object { $_.Class -eq 'non-adr' } | ForEach-Object { $_.Name })
            fixtures = @($files | Where-Object { $_.Class -eq 'fixture' } | ForEach-Object { $_.Name })
            samples = @($files | Where-Object { $_.Class -eq 'sample' }).Count
            source_link = "$($c.url)/tree/$head/$($c.adrDir)"
            working_tree_modifications = @(($dirty -split "`n") | Where-Object { $_ }).Count
            checkout = 'git, depth 1, blob:none, sparse (all except .github/.claude/.vscode/.devcontainer), core.autocrlf=false'
        }
    }
    Write-Json (Join-Path $ManifestsDir 'corpus-manifest.json') $manifest
}

# --------------------------------------------------------------------------
# Phase: Environment
# --------------------------------------------------------------------------
function Invoke-Environment {
    Write-Step 'Record evaluation environment'
    if (-not $SkipBuild) {
        $b = Invoke-Tool -FilePath 'cargo' -Arguments @('build', '--workspace', '--release') -WorkingDirectory $RepoRoot -Timeout 1800
        if ($b.ExitCode -ne 0) { throw "release build failed: $($b.Stderr)" }
    }
    $os = Get-CimInstance Win32_OperatingSystem
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $rules = ConvertFrom-JsonText (Invoke-Madrguard @('rules', '--format', 'json')).Stdout
    $envInfo = [ordered]@{
        date = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
        madrguard_revision = (Invoke-Tool -FilePath 'git' -Arguments @('rev-parse', 'HEAD') -WorkingDirectory $RepoRoot).Stdout.Trim()
        madrguard_worktree_status = (Invoke-Tool -FilePath 'git' -Arguments @('status', '--porcelain') -WorkingDirectory $RepoRoot).Stdout.Trim()
        madrguard_version = (Invoke-Madrguard @('--version')).Stdout.Trim()
        binary = 'target\release\madrguard.exe'
        binary_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $Exe).Hash.ToLowerInvariant()
        build_profile = 'release (cargo build --workspace --release)'
        rustc = (Invoke-Tool -FilePath 'rustc' -Arguments @('--version')).Stdout.Trim()
        cargo = (Invoke-Tool -FilePath 'cargo' -Arguments @('--version')).Stdout.Trim()
        os = "$($os.Caption) $($os.Version) ($($os.OSArchitecture))"
        cpu = "$($cpu.Name.Trim()) ($($cpu.NumberOfLogicalProcessors) logical processors)"
        memory_gb = [math]::Round($os.TotalVisibleMemorySize / 1MB, 1)
        powershell = $PSVersionTable.PSVersion.ToString()
        git = (Invoke-Tool -FilePath 'git' -Arguments @('--version')).Stdout.Trim()
        configuration = 'empty madrguard.toml passed with --config (built-in defaults); --root set to the corpus repository root'
        profile = 'madr-4 (the only implemented profile)'
        enabled_rules = @($rules | ForEach-Object { Get-Val $_ 'id' })
        network_validation = 'disabled (no --check-links, links.network = false)'
        timeout_seconds_per_invocation = $TimeoutSeconds
    }
    Write-Json (Join-Path $ManifestsDir 'environment.json') $envInfo
}

# --------------------------------------------------------------------------
# Phase: Run (modes A, B, C)
# --------------------------------------------------------------------------
function Get-CommonArgs($Corpus, [string]$Root = $null) {
    if (-not $Root) { $Root = Get-RepoPath $Corpus }
    @('--config', $DefaultConfig, '--root', $Root)
}

function Invoke-Run {
    Write-Step 'Mode A/B/C: per-document and per-directory runs'
    $runRows = @(); $fileRows = @(); $checks = @(); $locationProblems = @(); $units = @{}
    $abDiffs = @()
    foreach ($c in $Corpora) {
        $root = Get-RepoPath $c
        $adrDir = Join-Path $root ($c.adrDir -replace '/', '\')
        $outDir = Join-Path $ResultsDir "dir\$($c.id)"
        New-Dir $outDir
        Write-Host "    $($c.id)"

        # Mode B in every output format; Mode C checks.
        $dirReport = $null
        foreach ($fmt in @('json', 'human', 'errorformat', 'github-actions', 'human-verbose')) {
            $fmtArgs = @('-f', $fmt)
            if ($fmt -eq 'human-verbose') { $fmtArgs = @('-f', 'human', '-v') }
            $r = Invoke-Madrguard (@('check', $adrDir) + (Get-CommonArgs $c) + $fmtArgs)
            Write-Text (Join-Path $outDir "$fmt.out") $r.Stdout
            Write-Text (Join-Path $outDir "$fmt.err") $r.Stderr
            $runRows += [pscustomobject]@{ corpus = $c.id; mode = 'B'; format = $fmt; exit = $r.ExitCode; duration_ms = $r.DurationMs; timed_out = $r.TimedOut; stderr_bytes = $r.Stderr.Length; stdout_bytes = $r.Stdout.Length }
            $hasEsc = $r.Stdout.Contains([string][char]27)
            $checks += [pscustomobject]@{ corpus = $c.id; check = "no-escape-sequences/$fmt"; passed = (-not $hasEsc); detail = '' }
            $checks += [pscustomobject]@{ corpus = $c.id; check = "stderr-empty/$fmt"; passed = ($r.Stderr.Length -eq 0); detail = $r.Stderr.Trim() }
            $checks += [pscustomobject]@{ corpus = $c.id; check = "no-timeout/$fmt"; passed = (-not $r.TimedOut); detail = '' }
            if ($fmt -eq 'json') {
                try { $dirReport = ConvertFrom-JsonText $r.Stdout; $ok = $true; $detail = '' } catch { $ok = $false; $detail = $_.Exception.Message }
                $checks += [pscustomobject]@{ corpus = $c.id; check = 'json-valid'; passed = $ok; detail = $detail }
                if ($ok) {
                    $exp = Get-ExpectedExit $dirReport
                    $checks += [pscustomobject]@{ corpus = $c.id; check = 'exit-code-matches-findings/json'; passed = ($exp -eq $r.ExitCode); detail = "expected $exp, got $($r.ExitCode)" }
                    $sum = Get-Val $dirReport 'summary'
                    $diags = Get-Diagnostics $dirReport
                    $nErr = @($diags | Where-Object { (Get-Val $_ 'severity') -eq 'error' }).Count
                    $nWarn = @($diags | Where-Object { (Get-Val $_ 'severity') -eq 'warning' }).Count
                    $nInfo = @($diags | Where-Object { (Get-Val $_ 'severity') -eq 'info' }).Count
                    $consistent = ((Get-Val $sum 'errors') -eq $nErr -and (Get-Val $sum 'warnings') -eq $nWarn -and (Get-Val $sum 'infos') -eq $nInfo)
                    $checks += [pscustomobject]@{ corpus = $c.id; check = 'json-summary-matches-diagnostics'; passed = $consistent; detail = "summary $(Get-Val $sum 'errors')/$(Get-Val $sum 'warnings')/$(Get-Val $sum 'infos') vs list $nErr/$nWarn/$nInfo" }
                    foreach ($d in $diags) {
                        $t = Test-Location $d $root
                        if ($t.Unit) { if (-not $units.ContainsKey($t.Unit)) { $units[$t.Unit] = 0 }; $units[$t.Unit]++ }
                        if ($t.Problem) { $locationProblems += [pscustomobject]@{ corpus = $c.id; rule = (Get-Val $d 'rule_id'); path = (Get-Val (Get-Val $d 'location') 'path'); problem = $t.Problem } }
                        foreach ($rel in @(Get-Val $d 'related')) {
                            if ($null -eq $rel) { continue }
                            $t2 = Test-Location $rel $root
                            if ($t2.Problem) { $locationProblems += [pscustomobject]@{ corpus = $c.id; rule = "$(Get-Val $d 'rule_id') (related)"; path = (Get-Val (Get-Val $rel 'location') 'path'); problem = $t2.Problem } }
                        }
                    }
                }
            }
            elseif ($null -ne $dirReport) {
                $count = @(Get-Diagnostics $dirReport).Count
                if ($fmt -eq 'human') {
                    $m = [regex]::Match($r.Stdout, 'Found (\d+) problems? \((\d+) errors?, (\d+) warnings?, (\d+) info\)')
                    $humanCount = 0
                    if ($m.Success) { $humanCount = [int]$m.Groups[1].Value }
                    $checks += [pscustomobject]@{ corpus = $c.id; check = 'human-count-matches-json'; passed = ($humanCount -eq $count); detail = "human $humanCount, json $count" }
                    $hdr = @([regex]::Matches($r.Stdout, '(?m)^\S.*:\d+:\d+: (error|warning|info)\[MG\d+\]|^\S.*: (error|warning|info)\[MG\d+\]')).Count
                    $checks += [pscustomobject]@{ corpus = $c.id; check = 'human-diagnostic-headers-match-json'; passed = ($hdr -eq $count); detail = "human headers $hdr, json $count" }
                }
                elseif ($fmt -eq 'errorformat') {
                    $n = @(($r.Stdout -split "`n") | Where-Object { $_ -match ': (error|warning|info): \[MG\d+\]' }).Count
                    $checks += [pscustomobject]@{ corpus = $c.id; check = 'errorformat-count-matches-json'; passed = ($n -eq $count); detail = "errorformat $n, json $count" }
                }
                elseif ($fmt -eq 'github-actions') {
                    $n = @(($r.Stdout -split "`n") | Where-Object { $_ -match '^::(error|warning|notice) ' }).Count
                    $checks += [pscustomobject]@{ corpus = $c.id; check = 'github-actions-count-matches-json'; passed = ($n -eq $count); detail = "github-actions $n, json $count" }
                }
                $checks += [pscustomobject]@{ corpus = $c.id; check = "exit-code-consistent/$fmt"; passed = ($r.ExitCode -eq (Get-ExpectedExit $dirReport)); detail = "got $($r.ExitCode)" }
            }
        }
        # JSON written to a file must equal the stdout report and leave stdout free of it.
        $tmpOut = Join-Path $outDir 'json-file.json'
        if (Test-Path -LiteralPath $tmpOut) { Remove-Item -LiteralPath $tmpOut }
        $r = Invoke-Madrguard (@('check', $adrDir) + (Get-CommonArgs $c) + @('-f', 'json', '-o', $tmpOut))
        $fileText = [System.IO.File]::ReadAllText($tmpOut)
        $checks += [pscustomobject]@{ corpus = $c.id; check = 'json-output-file-equals-stdout'; passed = ($fileText -eq [System.IO.File]::ReadAllText((Join-Path $outDir 'json.out'))); detail = "stdout bytes with -o: $($r.Stdout.Length)" }
        $checks += [pscustomobject]@{ corpus = $c.id; check = 'stdout-clean-with-output-file'; passed = (-not ($r.Stdout -match '^\s*[\{\[]')); detail = $r.Stdout.Trim() }

        # Mode A: one invocation per Markdown file.
        $filesOut = Join-Path $ResultsDir "files\$($c.id)"
        New-Dir $filesOut
        $dirByPath = @{}
        if ($null -ne $dirReport) {
            foreach ($d in (Get-Diagnostics $dirReport)) {
                $rid = Get-Val $d 'rule_id'
                if ($rid -like 'MG5*') { continue }
                $p = Get-Val (Get-Val $d 'location') 'path'
                if (-not $dirByPath.ContainsKey($p)) { $dirByPath[$p] = New-Object System.Collections.Generic.List[string] }
                $dirByPath[$p].Add((Get-DiagKey $d -WithLocation))
            }
        }
        foreach ($f in (Get-AdrFiles $c)) {
            $r = Invoke-Madrguard (@('check', $f.FullName) + (Get-CommonArgs $c) + @('-f', 'json'))
            Write-Text (Join-Path $filesOut "$($f.Name).json") $r.Stdout
            if ($r.Stderr) { Write-Text (Join-Path $filesOut "$($f.Name).err") $r.Stderr }
            $rep = $null; $valid = $true
            try { $rep = ConvertFrom-JsonText $r.Stdout } catch { $valid = $false }
            $diags = @(); if ($valid) { $diags = Get-Diagnostics $rep }
            $byRule = @{}
            foreach ($d in $diags) { $k = Get-Val $d 'rule_id'; if (-not $byRule.ContainsKey($k)) { $byRule[$k] = 0 }; $byRule[$k]++ }
            $failures = 0; if ($valid) { $failures = @(@(Get-Val $rep 'failures') | Where-Object { $null -ne $_ }).Count }
            $fileRows += [pscustomobject]@{
                corpus = $c.id; file = $f.Rel; class = $f.Class; bytes = (Get-Item -LiteralPath $f.FullName).Length
                exit = $r.ExitCode; expected_exit = $(if ($valid) { Get-ExpectedExit $rep } else { '' })
                json_valid = $valid; diagnostics = $diags.Count
                errors = @($diags | Where-Object { (Get-Val $_ 'severity') -eq 'error' }).Count
                warnings = @($diags | Where-Object { (Get-Val $_ 'severity') -eq 'warning' }).Count
                by_rule = (($byRule.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Value)" }) -join ';')
                failures = $failures; duration_ms = $r.DurationMs; timed_out = $r.TimedOut
                stderr = $r.Stderr.Trim(); crashed = ($r.ExitCode -notin @(0, 1, 2) -or $r.Stderr -match 'panicked')
            }
            # Mode A versus Mode B for document-scoped rules (same root, same files on disk).
            if ($valid) {
                $a = @($diags | Where-Object { (Get-Val $_ 'rule_id') -notlike 'MG5*' } | ForEach-Object { Get-DiagKey $_ -WithLocation } | Sort-Object)
                $b = @(); if ($dirByPath.ContainsKey($f.Rel)) { $b = @($dirByPath[$f.Rel] | Sort-Object) }
                $onlyA = @($a | Where-Object { $b -notcontains $_ }); $onlyB = @($b | Where-Object { $a -notcontains $_ })
                if ($onlyA.Count -or $onlyB.Count -or $a.Count -ne $b.Count) {
                    $abDiffs += [pscustomobject]@{ corpus = $c.id; file = $f.Rel; only_individual = ($onlyA -join ' || '); only_directory = ($onlyB -join ' || '); count_individual = $a.Count; count_directory = $b.Count }
                }
            }
        }
    }
    Write-Csv (Join-Path $ResultsDir 'mode-b-runs.csv') $runRows
    Write-Csv (Join-Path $ResultsDir 'mode-a-files.csv') $fileRows
    Write-Csv (Join-Path $ResultsDir 'mode-c-checks.csv') $checks
    Write-Csv (Join-Path $ResultsDir 'location-problems.csv') $locationProblems
    Write-Csv (Join-Path $ResultsDir 'mode-a-vs-b.csv') $abDiffs
    Write-Json (Join-Path $ResultsDir 'location-units.json') $units
}

# --------------------------------------------------------------------------
# Phase: Profiles (mode D)
# --------------------------------------------------------------------------
function Invoke-Profiles {
    Write-Step 'Mode D: rule selection, exclusions, severities, configuration'
    $rows = @()
    $cfgDir = Join-Path $ManifestsDir 'profiles'
    New-Dir $cfgDir
    $configs = [ordered]@{
        'severity-mg401-info' = "[severity]`nMG401 = `"info`"`n"
        'list-marker-dash' = "[style]`nlist_marker = `"-`"`n"
        'list-marker-consistent' = "[style]`nlist_marker = `"consistent`"`n"
        'profile-madr-3' = "[lint]`nprofile = `"madr-3`"`n"
        'unknown-key' = "[lint]`nselct = [`"MG1`"]`n"
        'severity-unknown-rule' = "[severity]`nMG999 = `"info`"`n"
        'no-contiguous' = "[organization]`nrequire_contiguous_numbers = false`n"
    }
    foreach ($k in $configs.Keys) { Write-Text (Join-Path $cfgDir "$k.toml") $configs[$k] }
    foreach ($c in @($Corpora | Where-Object { $_.id -in @('JabRef_jabref', 'microsoft_semantic-kernel') })) {
        $root = Get-RepoPath $c
        $adrDir = Join-Path $root ($c.adrDir -replace '/', '\')
        $baseRun = Invoke-Madrguard (@('check', $adrDir) + (Get-CommonArgs $c) + @('-f', 'json'))
        $base = ConvertFrom-JsonText $baseRun.Stdout
        $baseDiags = Get-Diagnostics $base
        $baseCount = $baseDiags.Count
        $mg4 = @($baseDiags | Where-Object { (Get-Val $_ 'rule_id') -like 'MG4*' }).Count
        $mg1 = @($baseDiags | Where-Object { (Get-Val $_ 'rule_id') -like 'MG1*' }).Count
        $mg108 = @($baseDiags | Where-Object { (Get-Val $_ 'rule_id') -eq 'MG108' }).Count
        $mg401 = @($baseDiags | Where-Object { (Get-Val $_ 'rule_id') -eq 'MG401' }).Count
        $errors = @($baseDiags | Where-Object { (Get-Val $_ 'severity') -eq 'error' }).Count
        $cases = @(
            @{ name = 'select MG1'; args = @('--select', 'MG1'); expect = { param($r, $j) $j -and @((Get-Diagnostics $j) | Where-Object { (Get-Val $_ 'rule_id') -notlike 'MG1*' }).Count -eq 0 -and (Get-Diagnostics $j).Count -eq $mg1 }; text = "only MG1xx, $mg1 diagnostics" }
            @{ name = 'ignore MG4'; args = @('--ignore', 'MG4'); expect = { param($r, $j) $j -and (Get-Diagnostics $j).Count -eq ($baseCount - $mg4) }; text = "$($baseCount - $mg4) diagnostics" }
            @{ name = 'select by name'; args = @('--select', 'missing-justification'); expect = { param($r, $j) $j -and (Get-Diagnostics $j).Count -eq $mg108 }; text = "$mg108 MG108 diagnostics" }
            @{ name = 'select lowercase id'; args = @('--select', 'mg108'); expect = { param($r, $j) $j -and (Get-Diagnostics $j).Count -eq $mg108 }; text = "$mg108 MG108 diagnostics (IDs are case-insensitive)" }
            @{ name = 'fail-on error'; args = @('--fail-on', 'error'); expect = { param($r, $j) $r.ExitCode -eq $(if ($errors -gt 0) { 1 } else { 0 }) }; text = "exit $(if ($errors -gt 0) { 1 } else { 0 }) ($errors errors)" }
            @{ name = 'fail-on info'; args = @('--fail-on', 'info'); expect = { param($r, $j) $r.ExitCode -eq $(if ($baseCount -gt 0) { 1 } else { 0 }) }; text = 'exit 1 if any diagnostic' }
            @{ name = 'severity override MG401=info'; args = @('--config', (Join-Path $cfgDir 'severity-mg401-info.toml')); expect = { param($r, $j) $j -and @((Get-Diagnostics $j) | Where-Object { (Get-Val $_ 'rule_id') -eq 'MG401' -and (Get-Val $_ 'severity') -ne 'info' }).Count -eq 0 -and @((Get-Diagnostics $j) | Where-Object { (Get-Val $_ 'rule_id') -eq 'MG401' }).Count -eq $mg401 }; text = "$mg401 MG401 diagnostics, all info" }
            @{ name = 'list_marker = "-"'; args = @('--config', (Join-Path $cfgDir 'list-marker-dash.toml')); expect = { param($r, $j) $j -and $r.ExitCode -in 0, 1 }; text = 'runs; MG401 count changes' }
            @{ name = 'list_marker = consistent'; args = @('--config', (Join-Path $cfgDir 'list-marker-consistent.toml')); expect = { param($r, $j) $j -and $r.ExitCode -in 0, 1 }; text = 'runs; MG401 count changes' }
            @{ name = 'unsupported profile madr-3'; args = @('--config', (Join-Path $cfgDir 'profile-madr-3.toml')); expect = { param($r, $j) $r.ExitCode -eq 2 -and $r.Stderr }; text = 'exit 2 with message' }
            @{ name = 'unknown config key'; args = @('--config', (Join-Path $cfgDir 'unknown-key.toml')); expect = { param($r, $j) $r.ExitCode -eq 2 -and $r.Stderr }; text = 'exit 2 with message' }
            @{ name = 'unknown rule in severity'; args = @('--config', (Join-Path $cfgDir 'severity-unknown-rule.toml')); expect = { param($r, $j) $r.ExitCode -eq 2 -and $r.Stderr }; text = 'exit 2 with message' }
            @{ name = 'unknown rule selector'; args = @('--select', 'MG999'); expect = { param($r, $j) $r.ExitCode -eq 2 -and $r.Stderr }; text = 'exit 2 with message' }
            @{ name = 'invalid fail-on value'; args = @('--fail-on', 'fatal'); expect = { param($r, $j) $r.ExitCode -eq 2 }; text = 'exit 2' }
            @{ name = 'no contiguous numbering'; args = @('--config', (Join-Path $cfgDir 'no-contiguous.toml')); expect = { param($r, $j) $j -and @((Get-Diagnostics $j) | Where-Object { (Get-Val $_ 'rule_id') -eq 'MG504' }).Count -eq 0 }; text = 'no MG504' }
        )
        foreach ($case in $cases) {
            $caseArgs = @($case.args)
            $common = Get-CommonArgs $c
            if ($caseArgs -contains '--config') { $common = @('--root', $root) }
            $r = Invoke-Madrguard (@('check', $adrDir) + $common + @('-f', 'json') + $caseArgs)
            $j = $null; try { if ($r.Stdout.Trim()) { $j = ConvertFrom-JsonText $r.Stdout } } catch { }
            $ok = [bool](& $case.expect $r $j)
            $actualCount = ''; if ($j) { $actualCount = (Get-Diagnostics $j).Count }
            $rows += [pscustomobject]@{ corpus = $c.id; case = $case.name; arguments = ($caseArgs -join ' ').Replace($WorkDir, '<work>'); expected = $case.text; exit = $r.ExitCode; diagnostics = $actualCount; stderr = $r.Stderr.Trim().Replace($WorkDir, '<work>'); passed = $ok }
        }
    }
    # Operational error handling (corpus-independent).
    $jab = $Corpora[0]; $root = Get-RepoPath $jab
    $other = @(
        @{ name = 'nonexistent path'; args = @('check', (Join-Path $root 'no-such-dir'), '--config', $DefaultConfig, '--root', $root); expect = 2 }
        @{ name = 'existing output without --force'; args = @('check', (Join-Path $root 'docs\decisions\0002-use-slf4j-for-logging.md'), '--config', $DefaultConfig, '--root', $root, '-o', $DefaultConfig); expect = 2 }
        @{ name = 'non-Markdown file'; args = @('check', (Join-Path $root 'build.gradle.kts'), '--config', $DefaultConfig, '--root', $root); expect = 2 }
        @{ name = 'unknown subcommand'; args = @('lint', '.'); expect = 2 }
        @{ name = 'explain unknown rule'; args = @('explain', 'MG999'); expect = 2 }
        @{ name = 'explain known rule'; args = @('explain', 'MG108'); expect = 0 }
        @{ name = '--config in another directory without --root (root = config directory)'; args = @('check', (Join-Path $root 'docs\decisions'), '--config', $DefaultConfig); expect = 2 }
        @{ name = 'stdin without --stdin-filename'; args = @('check', '-', '--config', $DefaultConfig); expect = 'any'; stdin = $true }
    )
    foreach ($o in $other) {
        $stdin = $null; if ($o.ContainsKey('stdin')) { $stdin = $Utf8.GetBytes("# Title`n") }
        $r = Invoke-Madrguard -Arguments $o.args -StdinBytes $stdin
        $ok = ($o.expect -eq 'any' -and $r.ExitCode -in 0, 1, 2) -or ($r.ExitCode -eq $o.expect)
        $rows += [pscustomobject]@{ corpus = '-'; case = $o.name; arguments = ($o.args -join ' ').Replace($WorkDir, '<work>'); expected = "exit $($o.expect)"; exit = $r.ExitCode; diagnostics = ''; stderr = $r.Stderr.Trim().Replace($WorkDir, '<work>'); passed = $ok }
    }
    # Configuration discovery crosses repository boundaries: without --config, a
    # madrguard.toml above the corpus repository (here: the madrguard repo) is used.
    $r = Invoke-Madrguard @('check', (Join-Path $root 'docs\decisions'), '-f', 'json')
    $j = $null; try { $j = ConvertFrom-JsonText $r.Stdout } catch { }
    $docs = ''; if ($j) { $docs = Get-Val $j 'documents_checked' }
    $rows += [pscustomobject]@{ corpus = $jab.id; case = 'config discovery without --config (nested Git repository)'; arguments = 'check <repo>/docs/decisions'; expected = 'the nested repository is the project; outer madrguard.toml not used; documents checked'; exit = $r.ExitCode; diagnostics = "documents_checked=$docs"; stderr = $r.Stderr.Trim(); passed = ($docs -gt 0) }
    Write-Csv (Join-Path $ResultsDir 'mode-d-profiles.csv') $rows
}

# --------------------------------------------------------------------------
# Phase: Determinism (mode E)
# --------------------------------------------------------------------------
function Invoke-Determinism {
    Write-Step 'Mode E: determinism and line-ending independence'
    $rows = @()
    foreach ($c in $Corpora) {
        $root = Get-RepoPath $c
        $adrDir = Join-Path $root ($c.adrDir -replace '/', '\')
        foreach ($fmt in @('json', 'human')) {
            $hashes = @(); $exits = @()
            for ($i = 1; $i -le $Repetitions; $i++) {
                $r = Invoke-Madrguard (@('check', $adrDir) + (Get-CommonArgs $c) + @('-f', $fmt))
                $hashes += Get-Sha256Text $r.Stdout; $exits += $r.ExitCode
            }
            $rows += [pscustomobject]@{ corpus = $c.id; comparison = "repeat x$Repetitions ($fmt)"; identical = (@($hashes | Select-Object -Unique).Count -eq 1 -and @($exits | Select-Object -Unique).Count -eq 1); detail = (($hashes | ForEach-Object { $_.Substring(0, 12) }) -join ',') + " exits=$($exits -join ',')" }
        }
        $crlfRoot = Join-Path $CrlfReposDir $c.id
        if (Test-Path -LiteralPath $crlfRoot) {
            $crlfDir = Join-Path $crlfRoot ($c.adrDir -replace '/', '\')
            $lf = ConvertFrom-JsonText (Invoke-Madrguard (@('check', $adrDir) + (Get-CommonArgs $c) + @('-f', 'json'))).Stdout
            $cr = ConvertFrom-JsonText (Invoke-Madrguard (@('check', $crlfDir) + (Get-CommonArgs $c $crlfRoot) + @('-f', 'json'))).Stdout
            $a = @(Get-Diagnostics $lf | ForEach-Object { Get-DiagKey $_ -WithLocation })
            $b = @(Get-Diagnostics $cr | ForEach-Object { Get-DiagKey $_ -WithLocation })
            $onlyLf = @($a | Where-Object { $b -notcontains $_ }); $onlyCr = @($b | Where-Object { $a -notcontains $_ })
            $rows += [pscustomobject]@{ corpus = $c.id; comparison = 'LF checkout vs CRLF checkout (rule, path, message, line:column)'; identical = ($onlyLf.Count -eq 0 -and $onlyCr.Count -eq 0 -and $a.Count -eq $b.Count); detail = "LF=$($a.Count) CRLF=$($b.Count) onlyLF=[$($onlyLf -join ' || ')] onlyCRLF=[$($onlyCr -join ' || ')]" }
        }
    }
    Write-Csv (Join-Path $ResultsDir 'mode-e-determinism.csv') $rows
}

# --------------------------------------------------------------------------
# Phase: Performance
# --------------------------------------------------------------------------
function Invoke-Performance {
    Write-Step 'Performance measurements'
    $rows = @()
    for ($i = 1; $i -le 20; $i++) {
        $r = Invoke-Madrguard @('--version')
        $rows += [pscustomobject]@{ corpus = '-'; kind = 'startup (--version)'; target = '-'; run = $i; documents = 0; bytes = 0; duration_ms = $r.DurationMs; exit = $r.ExitCode; peak_working_set_kb = [math]::Round($r.PeakWorkingSetBytes / 1KB); timed_out = $r.TimedOut }
    }
    foreach ($c in $Corpora) {
        Write-Host "    $($c.id)"
        $root = Get-RepoPath $c
        $adrDir = Join-Path $root ($c.adrDir -replace '/', '\')
        $files = @(Get-AdrFiles $c)
        $bytes = ($files | ForEach-Object { (Get-Item -LiteralPath $_.FullName).Length } | Measure-Object -Sum).Sum
        for ($i = 1; $i -le ($Repetitions + 2); $i++) {
            $r = Invoke-Madrguard (@('check', $adrDir) + (Get-CommonArgs $c) + @('-f', 'json', '-q'))
            $kind = 'directory'; if ($i -eq 1) { $kind = 'directory (first run)' }
            $rows += [pscustomobject]@{ corpus = $c.id; kind = $kind; target = $c.adrDir; run = $i; documents = $files.Count; bytes = $bytes; duration_ms = $r.DurationMs; exit = $r.ExitCode; peak_working_set_kb = [math]::Round($r.PeakWorkingSetBytes / 1KB); timed_out = $r.TimedOut }
        }
        for ($i = 1; $i -le $Repetitions; $i++) {
            foreach ($f in $files) {
                $r = Invoke-Madrguard (@('check', $f.FullName) + (Get-CommonArgs $c) + @('-f', 'json', '-q'))
                $rows += [pscustomobject]@{ corpus = $c.id; kind = 'document'; target = $f.Rel; run = $i; documents = 1; bytes = (Get-Item -LiteralPath $f.FullName).Length; duration_ms = $r.DurationMs; exit = $r.ExitCode; peak_working_set_kb = [math]::Round($r.PeakWorkingSetBytes / 1KB); timed_out = $r.TimedOut }
            }
        }
    }
    $all = @($Corpora | ForEach-Object { Join-Path (Get-RepoPath $_) ($_.adrDir -replace '/', '\') })
    $docs = (@($Corpora | ForEach-Object { @(Get-AdrFiles $_).Count }) | Measure-Object -Sum).Sum
    for ($i = 1; $i -le $Repetitions; $i++) {
        $r = Invoke-Madrguard (@('check') + $all + @('--config', $DefaultConfig, '--root', $ReposDir, '-f', 'json', '-q'))
        $rows += [pscustomobject]@{ corpus = 'all'; kind = 'all directories in one run'; target = '-'; run = $i; documents = $docs; bytes = 0; duration_ms = $r.DurationMs; exit = $r.ExitCode; peak_working_set_kb = [math]::Round($r.PeakWorkingSetBytes / 1KB); timed_out = $r.TimedOut }
    }
    Write-Csv (Join-Path $ResultsDir 'performance-raw.csv') $rows
}

# --------------------------------------------------------------------------
# Phase: Mutations
# --------------------------------------------------------------------------
$Nl = "`n"
# Non-ASCII test strings are built from code points: Windows PowerShell 5.1
# reads BOM-less scripts in the ANSI code page.
function ConvertFrom-CodePoints([int[]]$Points) { -join ($Points | ForEach-Object { [char]::ConvertFromUtf32($_) }) }
# Latin letters with diacritics, an em dash, Japanese text, an emoji and Hebrew (RTL).
$UnicodeSentence = (ConvertFrom-CodePoints @(0xDC, 0x6E, 0xEF, 0x63, 0xF6, 0x64, 0xE9)) + ' ' + (ConvertFrom-CodePoints @(0x2014)) + ' ' +
    (ConvertFrom-CodePoints @(0x65E5, 0x672C, 0x8A9E, 0x20, 0x30C6, 0x30AD, 0x30B9, 0x30C8)) + ', emoji ' + (ConvertFrom-CodePoints @(0x1F680)) +
    ' and RTL ' + (ConvertFrom-CodePoints @(0x5E9, 0x5DC, 0x5D5, 0x5DD)) + '.'
# Heading with umlauts and an em dash; GitHub keeps the letters and drops the dash.
$UnicodeHeading = (ConvertFrom-CodePoints @(0xDC)) + 'berlegungen ' + (ConvertFrom-CodePoints @(0x2014)) + ' ' + (ConvertFrom-CodePoints @(0xC4)) + 'pfel'
$UnicodeAnchor = (ConvertFrom-CodePoints @(0xFC)) + 'berlegungen--' + (ConvertFrom-CodePoints @(0xE4)) + 'pfel'

function Split-FrontMatter([string]$Text) {
    $m = [regex]::Match($Text, '\A---\r?\n[\s\S]*?\r?\n(---|\.\.\.)\r?\n')
    if ($m.Success) { return @($m.Value, $Text.Substring($m.Length)) }
    return @('', $Text)
}
function Edit-Body([string]$Text, [scriptblock]$Transform) {
    $parts = Split-FrontMatter $Text
    $body = & $Transform $parts[1]
    if ($null -eq $body) { return $null }
    return $parts[0] + $body
}
function Remove-Section([string]$Body, [string]$HeadingPattern, [switch]$KeepHeading) {
    $m = [regex]::Match($Body, "(?ms)^(##\s+$HeadingPattern\s*\r?\n)(.*?)(?=^##\s|\z)")
    if (-not $m.Success) { return $null }
    $replacement = ''
    if ($KeepHeading) { $replacement = $m.Groups[1].Value + $Nl }
    return $Body.Substring(0, $m.Index) + $replacement + $Body.Substring($m.Index + $m.Length)
}

function Get-Mutations {
    @(
        @{ id = 'M01'; name = 'remove title'; add = @('MG101'); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^# .*\r?\n'); if ($m.Success) { $b.Remove($m.Index, $m.Length) } } } }
        @{ id = 'M02'; name = 'remove Decision Outcome section'; add = @('MG104'); f = { param($t) Edit-Body $t { param($b) Remove-Section $b 'Decision Outcome' } } }
        @{ id = 'M03'; name = 'empty Context section'; add = @('MG105'); f = { param($t) Edit-Body $t { param($b) Remove-Section $b 'Context and Problem Statement' -KeepHeading } } }
        @{ id = 'M04'; name = 'malformed YAML (unclosed flow sequence)'; add = @('MG201'); f = { param($t) if ($t -match '\A---\r?\n') { $t -replace '\A---\r?\n', "---`ntags: [alpha, beta`n" } } }
        @{ id = 'M05'; name = 'duplicate front matter key'; add = @('MG202'); f = { param($t) $m = [regex]::Match($t, '\A---\r?\n([A-Za-z-]+:[^\r\n]*\r?\n)'); if ($m.Success) { $t.Insert($m.Index + $m.Length, $m.Groups[1].Value) } } }
        @{ id = 'M06'; name = 'unclosed front matter'; add = @('MG201'); f = { param($t) $m = [regex]::Match($t, '\A(---\r?\n[\s\S]*?\r?\n)---\r?\n'); if ($m.Success) { $m.Groups[1].Value + $t.Substring($m.Length) } } }
        @{ id = 'M07'; name = 'empty front matter value'; add = @('MG205'); f = { param($t) if ($t -match '\A---\r?\n') { $t -replace '\A---\r?\n', "---`nconsulted:`n" } } }
        @{ id = 'M08'; name = 'date not YYYY-MM-DD'; add = @('MG206'); f = { param($t) $fm = (Split-FrontMatter $t)[0]; if ($fm -match '(?m)^date:') { ($fm -replace '(?m)^date:.*$', 'date: 2024-5-1') + (Split-FrontMatter $t)[1] } } }
        @{ id = 'M09'; name = 'existing relative link made broken'; add = @('MG301'); f = { param($t) $m = [regex]::Match($t, '\]\((?!https?:|#|mailto:)([^)\s#]+?)(\.md|\.png|\.svg)?([#)])'); if ($m.Success) { $t.Remove($m.Groups[1].Index, $m.Groups[1].Length).Insert($m.Groups[1].Index, $m.Groups[1].Value + '-zz-missing') } } }
        @{ id = 'M10'; name = 'append link to missing file'; add = @('MG301'); f = { param($t) $t + "${Nl}See [missing](does-not-exist-zz.md).${Nl}" } }
        @{ id = 'M11'; name = 'append missing image'; add = @('MG301'); f = { param($t) $t + "${Nl}![diagram](images/missing-zz.png)${Nl}" } }
        @{ id = 'M12'; name = 'append reference-style link to missing file'; add = @('MG301'); f = { param($t) $t + "${Nl}See [the notes][zz].${Nl}${Nl}[zz]: notes-zz-missing.md${Nl}" } }
        @{ id = 'M13'; name = 'append broken in-document anchor'; add = @('MG302'); f = { param($t) $t + "${Nl}See [x](#no-such-heading-zz).${Nl}" } }
        @{ id = 'M14'; name = 'append missing root-relative link'; add = @('MG303'); f = { param($t) $t + "${Nl}See [x](/no/such/file-zz.md).${Nl}" } }
        @{ id = 'M15'; name = 'append drive-letter link'; add = @('MG304'); f = { param($t) $t + "${Nl}See [x](C:\Users\someone\notes.md).${Nl}" } }
        @{ id = 'M16'; name = 'Considered Options heading level 2 -> 3'; add = @('MG110'); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^## (Considered Options|Considered Alternatives)'); if ($m.Success) { $b.Insert($m.Index, '#') } } } }
        @{ id = 'M17'; name = 'second level 1 heading'; add = @('MG109'); f = { param($t) $t + "${Nl}# Another Title${Nl}${Nl}Text.${Nl}" } }
        @{ id = 'M18'; name = 'Decision Outcome moved before Considered Options'; add = @('MG113'); f = { param($t) Edit-Body $t { param($b)
                    $o = [regex]::Match($b, '(?ms)^## Decision Outcome\s*\r?\n.*?(?=^##\s|\z)'); $c = [regex]::Match($b, '(?m)^## (Considered Options|Considered Alternatives)')
                    if ($o.Success -and $c.Success -and $c.Index -lt $o.Index) { $sec = $o.Value; if (-not $sec.EndsWith("`n")) { $sec += $Nl }; $b2 = $b.Remove($o.Index, $o.Length); $b2.Insert($c.Index, $sec + $Nl) } } } }
        @{ id = 'M19'; name = 'first list marker * -> -'; add = @('MG401'); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^\* '); if ($m.Success) { $b.Remove($m.Index, 1).Insert($m.Index, '-') } } } }
        @{ id = 'M20'; name = 'single trailing space on a paragraph line'; add = @('MG402'); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^[A-Z][^\r\n]*[a-z.](?=\r?\n\r?\n)'); if ($m.Success) { $b.Insert($m.Index + $m.Length, ' ') } } } }
        @{ id = 'M21'; name = 'chosen option renamed'; add = @('MG601'); f = { param($t) $m = [regex]::Match($t, '(?i)Chosen option: "([^"]+)"'); if ($m.Success) { $t.Remove($m.Groups[1].Index, $m.Groups[1].Length).Insert($m.Groups[1].Index, 'Zz Unlisted Option') } } }
        @{ id = 'M22'; name = 'justification replaced by embedded keywords (was, reasonable, easy)'; add = @('MG108'); f = { param($t) $m = [regex]::Match($t, '(?im)^(Chosen option: "[^"]+")[^\r\n]*$'); if ($m.Success) { $t.Remove($m.Index, $m.Length).Insert($m.Index, $m.Groups[1].Value + '. This was reasonable and easy.') } } }
        @{ id = 'M23'; name = 'chosen option statement left empty'; add = @('MG106'); f = { param($t) $m = [regex]::Match($t, '(?im)^Chosen option: [^\r\n]*$'); if ($m.Success) { $t.Remove($m.Index, $m.Length).Insert($m.Index, 'Chosen option:') } } }
        @{ id = 'M24'; name = 'chosen option moved to second paragraph'; add = @('MG107'); f = { param($t) $m = [regex]::Match($t, '(?m)^## Decision Outcome\s*\r?\n\r?\n'); if ($m.Success) { $t.Insert($m.Index + $m.Length, "We discussed this at length.${Nl}${Nl}") } } }
        @{ id = 'M25'; name = 'broken cross-document anchor to sibling ADR'; add = @('MG302'); sibling = $true; f = { param($t, $s) if ($s) { $t + "${Nl}See [the sibling decision]($($s.Name)#no-such-heading-zz).${Nl}" } } }
        @{ id = 'M26'; name = 'link to sibling ADR with wrong letter case'; add = @('MG301'); sibling = $true; f = { param($t, $s) if ($s) { $t + "${Nl}See [the sibling decision]($($s.Name.ToUpperInvariant().Replace('.MD', '.md'))).${Nl}" } } }
        @{ id = 'N01'; name = 'headings, dash list and broken link inside a fenced code block'; add = @(); f = { param($t) $t + "${Nl}``````markdown${Nl}# Fake Title${Nl}## Decision Outcome${Nl}- dash item${Nl}[x](missing-zz.md)${Nl}``````${Nl}" } }
        @{ id = 'N02'; name = 'headings inside an HTML comment'; add = @(); f = { param($t) $t + "${Nl}<!--${Nl}# Fake Title${Nl}## Considered Options${Nl}-->${Nl}" } }
        @{ id = 'N03'; name = 'LF -> CRLF'; add = @(); f = { param($t) ($t -replace "`r`n", "`n") -replace "`n", "`r`n" } }
        @{ id = 'N04'; name = 'UTF-8 BOM added'; add = @(); f = { param($t) [string][char]0xFEFF + $t } }
        @{ id = 'N05'; name = 'extra blank lines after headings'; add = @(); f = { param($t) Edit-Body $t { param($b) [regex]::Replace($b, '(?m)^(#{1,6} [^\r\n]*\r?\n)', "`$1${Nl}${Nl}") } } }
        @{ id = 'N06'; name = 'title as Setext heading'; add = @(); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^# ([^\r\n]+)\r?\n'); if ($m.Success) { $b.Remove($m.Index, $m.Length).Insert($m.Index, $m.Groups[1].Value + $Nl + ('=' * 5) + $Nl) } } } }
        @{ id = 'N07'; name = 'Context heading as Setext level 2'; add = @(); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^## (Context and Problem Statement)\s*\r?\n'); if ($m.Success) { $b.Remove($m.Index, $m.Length).Insert($m.Index, $m.Groups[1].Value + $Nl + ('-' * 29) + $Nl) } } } }
        @{ id = 'N08'; name = 'closing hashes on headings'; add = @(); f = { param($t) Edit-Body $t { param($b) [regex]::Replace($b, '(?m)^(##+ [^\r\n#]+?)[ \t]*(\r?)$', '$1 ##$2') } } }
        @{ id = 'N09'; name = 'Unicode text in context'; add = @(); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^## Context and Problem Statement\s*\r?\n\r?\n'); if ($m.Success) { $b.Insert($m.Index + $m.Length, "$UnicodeSentence${Nl}${Nl}") } } } }
        @{ id = 'N10'; name = 'Unicode heading with matching anchor link'; add = @(); f = { param($t) $t + "${Nl}### $UnicodeHeading${Nl}${Nl}See [here](#$UnicodeAnchor).${Nl}" } }
        @{ id = 'N11'; name = 'duplicate headings with -1 anchor'; add = @(); f = { param($t) $t + "${Nl}### Details${Nl}${Nl}A.${Nl}${Nl}### Details${Nl}${Nl}B, see [second](#details-1) and [first](#details).${Nl}" } }
        @{ id = 'N12'; name = 'hard line break (two trailing spaces)'; add = @(); f = { param($t) Edit-Body $t { param($b) $m = [regex]::Match($b, '(?m)^## Context and Problem Statement\s*\r?\n\r?\n'); if ($m.Success) { $b.Insert($m.Index + $m.Length, "First line  ${Nl}second line.${Nl}${Nl}") } } } }
        @{ id = 'N13'; name = 'emphasis in section heading'; add = @(); f = { param($t) Edit-Body $t { param($b) $b -replace '(?m)^## Decision Outcome', '## *Decision Outcome*' } } }
        @{ id = 'N14'; name = 'chosen option title in bold'; add = @(); f = { param($t) $m = [regex]::Match($t, '(?im)^Chosen option: "([^"]+)"'); if ($m.Success) { $t.Remove($m.Index, $m.Length).Insert($m.Index, "Chosen option: **`"$($m.Groups[1].Value)`"**") } } }
        @{ id = 'N15'; name = 'valid cross-document anchor to sibling ADR'; add = @(); sibling = $true; f = { param($t, $s) if ($s -and $s.Anchor) { $t + "${Nl}See [the sibling decision]($($s.Name)#$($s.Anchor)).${Nl}" } } }
        @{ id = 'G01'; name = 'undefined reference-style link (documented gap)'; add = @(); gap = $true; f = { param($t) $t + "${Nl}See [the notes][undefined-ref-zz].${Nl}" } }
    )
}

$MutationBases = @(
    @{ corpus = 'JabRef_jabref'; file = 'docs/decisions/0002-use-slf4j-for-logging.md'; sibling = 'docs/decisions/0001-use-crowdin-for-translations.md' }
    @{ corpus = 'JabRef_jabref'; file = 'docs/decisions/0006-only-translated-strings-in-language-file.md'; sibling = 'docs/decisions/0002-use-slf4j-for-logging.md' }
    @{ corpus = 'JabRef_jabref'; file = 'docs/decisions/0027-synchronization.md'; sibling = 'docs/decisions/0002-use-slf4j-for-logging.md' }
    @{ corpus = 'adr_madr'; file = 'docs/decisions/0013-use-yaml-front-matter-for-meta-data.md'; sibling = 'docs/decisions/0008-add-status-field.md' }
    @{ corpus = 'adr_madr'; file = 'docs/decisions/0015-include-consulting-informed-of-raci.md'; sibling = 'docs/decisions/0013-use-yaml-front-matter-for-meta-data.md' }
    @{ corpus = 'openshift_lvm-operator'; file = 'docs/decisions/0011-deletion-gates-pvc-pv-policy.md'; sibling = 'docs/decisions/0012-cel-vs-webhook-validation.md' }
    @{ corpus = 'winery_winery'; file = 'docs/adr/0021-use-logback-for-logging.md'; sibling = 'docs/adr/0023-use-maven-as-build-tool.md' }
    @{ corpus = 'operate-first_blueprint'; file = 'adr/0006-monitoring-structure.md'; sibling = 'adr/0007-alerting-setup.md' }
)

function Get-FirstHeadingAnchor([string]$Text) {
    $body = (Split-FrontMatter $Text)[1]
    $m = [regex]::Match($body, '(?m)^## ([^\r\n]+?)\s*$')
    if (-not $m.Success) { return $null }
    $s = $m.Groups[1].Value.ToLowerInvariant() -replace '[^\p{L}\p{N}\- _]', ''
    return ($s -replace ' ', '-')
}

function Invoke-StdinCheck([string]$Text, [string]$LogicalPath, [string]$Root) {
    $bytes = $Utf8.GetBytes($Text)
    # madrguard up to 0.3.0 resolves a relative --stdin-filename against the
    # working directory, not against --root, so the absolute path is passed.
    $abs = Join-Path $Root ($LogicalPath -replace '/', '\')
    $r = Invoke-Madrguard -Arguments @('check', '-', '--stdin-filename', $abs, '--config', $DefaultConfig, '--root', $Root, '-f', 'json') -StdinBytes $bytes
    $j = $null; try { $j = ConvertFrom-JsonText $r.Stdout } catch { }
    return [pscustomobject]@{ Run = $r; Report = $j }
}

function Invoke-Mutations {
    Write-Step 'Mutation testing (fed through stdin with --stdin-filename; corpus untouched)'
    $rows = @()
    $mutations = Get-Mutations
    foreach ($base in $MutationBases) {
        $c = $Corpora | Where-Object { $_.id -eq $base.corpus }
        $root = Get-RepoPath $c
        $full = Join-Path $root ($base.file -replace '/', '\')
        $orig = [System.IO.File]::ReadAllText($full, $Utf8)
        $sib = $null
        if ($base.sibling) {
            $sibText = [System.IO.File]::ReadAllText((Join-Path $root ($base.sibling -replace '/', '\')), $Utf8)
            $sib = [pscustomobject]@{ Name = (Split-Path -Leaf $base.sibling); Anchor = (Get-FirstHeadingAnchor $sibText) }
        }
        $baseline = Invoke-StdinCheck $orig $base.file $root
        $baseKeys = @(Get-Diagnostics $baseline.Report | ForEach-Object { "$(Get-Val $_ 'rule_id')|$(Get-Val $_ 'message')" })
        foreach ($m in $mutations) {
            $mutated = $null
            if ($m.ContainsKey('sibling')) { $mutated = & $m.f $orig $sib } else { $mutated = & $m.f $orig }
            # Ordinal comparison: culture-aware -eq ignores characters such as the BOM.
            if ($null -eq $mutated -or [string]::Equals([string]$mutated, $orig, [System.StringComparison]::Ordinal)) {
                $rows += [pscustomobject]@{ base = "$($base.corpus)/$($base.file)"; mutation = $m.id; name = $m.name; expected = (($m.add) -join ','); applicable = $false; baseline = $baseKeys.Count; added = ''; removed = ''; exit = ''; outcome = 'not applicable' }
                continue
            }
            $mfile = Join-Path $MutationsDir ("$($base.corpus)\" + ($base.file -replace '/', '\') + ".$($m.id).md")
            New-Dir (Split-Path -Parent $mfile)
            [System.IO.File]::WriteAllText($mfile, $mutated, $Utf8)
            $res = Invoke-StdinCheck $mutated $base.file $root
            $keys = @(Get-Diagnostics $res.Report | ForEach-Object { "$(Get-Val $_ 'rule_id')|$(Get-Val $_ 'message')" })
            $remaining = New-Object System.Collections.Generic.List[string]; $baseKeys | ForEach-Object { $remaining.Add($_) }
            $added = @()
            foreach ($k in $keys) { if ($remaining.Contains($k)) { [void]$remaining.Remove($k) } else { $added += $k } }
            $removed = @($remaining)
            $addedRules = @($added | ForEach-Object { ($_ -split '\|')[0] } | Select-Object -Unique)
            $outcome = 'as expected'
            if ($res.Run.ExitCode -notin 0, 1 -or $res.Run.TimedOut) { $outcome = "operational failure (exit $($res.Run.ExitCode))" }
            elseif ($m.add.Count -gt 0) {
                $missing = @($m.add | Where-Object { $addedRules -notcontains $_ })
                if ($missing.Count -gt 0) { $outcome = "MISSED: $($missing -join ',') (false negative)" }
                elseif (@($addedRules | Where-Object { $m.add -notcontains $_ }).Count -gt 0) { $outcome = 'as expected, plus additional diagnostics' }
            }
            elseif ($m.ContainsKey('gap')) { $outcome = 'not detected (documented gap)'; if ($added.Count -gt 0) { $outcome = 'detected' } }
            elseif ($added.Count -gt 0) { $outcome = 'UNEXPECTED diagnostics (false positive)' }
            elseif ($removed.Count -gt 0) { $outcome = 'as expected (some diagnostics removed)' }
            $rows += [pscustomobject]@{ base = "$($base.corpus)/$($base.file)"; mutation = $m.id; name = $m.name; expected = $(if ($m.add.Count) { '+' + ($m.add -join ',+') } else { 'no new diagnostics' }); applicable = $true; baseline = $baseKeys.Count; added = ($added -join ' || '); removed = ($removed -join ' || '); exit = $res.Run.ExitCode; outcome = $outcome }
        }
    }
    Write-Csv (Join-Path $ResultsDir 'mutations.csv') $rows

    Write-Step 'Workspace mutations (copies of ADR directories)'
    $wrows = @()
    foreach ($cid in @('JabRef_jabref', 'adr_madr')) {
        $c = $Corpora | Where-Object { $_.id -eq $cid }
        $src = Join-Path (Get-RepoPath $c) ($c.adrDir -replace '/', '\')
        $cases = @(
            @{ id = 'W00'; name = 'unmodified copy'; add = @(); act = { param($d) } }
            @{ id = 'W01'; name = 'duplicate ADR number'; add = @('MG502'); act = { param($d) $f = Get-ChildItem $d -Filter '0002-*.md' | Select-Object -First 1; Copy-Item $f.FullName (Join-Path $d '0002-duplicate-number-copy.md') } }
            @{ id = 'W02'; name = 'numbering gap (0005 removed)'; add = @('MG504'); act = { param($d) Get-ChildItem $d -Filter '0005-*.md' | Remove-Item } }
            @{ id = 'W03'; name = 'file name without number'; add = @('MG501'); act = { param($d) Set-Content -LiteralPath (Join-Path $d 'use-something.md') -Value "# Use something`n" -Encoding Ascii } }
            @{ id = 'W04'; name = 'unexpected non-Markdown file'; add = @('MG505'); act = { param($d) Set-Content -LiteralPath (Join-Path $d 'notes.txt') -Value 'notes' -Encoding Ascii } }
            @{ id = 'W05'; name = 'README.md added (ignored by default)'; add = @(); act = { param($d) Set-Content -LiteralPath (Join-Path $d 'README.md') -Value "# Decisions`n" -Encoding Ascii } }
            @{ id = 'W06'; name = 'numbering starts at 0003'; add = @('MG503'); act = { param($d) Get-ChildItem $d -File | Where-Object { $_.Name -match '^000[0-2]-.*\.md$' } | Remove-Item } }
            @{ id = 'W07'; name = 'number with 3 digits'; add = @('MG501'); act = { param($d) $f = Get-ChildItem $d -Filter '0003-*.md' | Select-Object -First 1; Rename-Item $f.FullName ($f.Name.Substring(1)) } }
        )
        $baseKeys = @()
        foreach ($case in $cases) {
            $copyRoot = Join-Path $MutationsDir "workspace\$cid-$($case.id)"
            if (Test-Path -LiteralPath $copyRoot) { Remove-Item -LiteralPath $copyRoot -Recurse -Force }
            $dst = Join-Path $copyRoot ($c.adrDir -replace '/', '\')
            New-Dir (Split-Path -Parent $dst)
            Copy-Item -LiteralPath $src -Destination $dst -Recurse
            & $case.act $dst
            $r = Invoke-Madrguard @('check', $dst, '--config', $DefaultConfig, '--root', $copyRoot, '-f', 'json')
            $j = ConvertFrom-JsonText $r.Stdout
            $keys = @(Get-Diagnostics $j | Where-Object { (Get-Val $_ 'rule_id') -like 'MG5*' } | ForEach-Object { Get-DiagKey $_ })
            if ($case.id -eq 'W00') { $baseKeys = $keys }
            $added = @($keys | Where-Object { $baseKeys -notcontains $_ })
            $addedRules = @($added | ForEach-Object { ($_ -split '\|')[0] } | Select-Object -Unique)
            $missing = @($case.add | Where-Object { $addedRules -notcontains $_ })
            $outcome = 'as expected'
            if ($missing.Count) { $outcome = "MISSED: $($missing -join ',')" }
            elseif ($case.add.Count -eq 0 -and $added.Count) { $outcome = 'UNEXPECTED diagnostics' }
            $wrows += [pscustomobject]@{ corpus = $cid; mutation = $case.id; name = $case.name; expected = $(if ($case.add.Count) { '+' + ($case.add -join ',+') } else { 'no new MG5xx' }); added = ($added -join ' || '); exit = $r.ExitCode; outcome = $outcome }
        }
    }
    Write-Csv (Join-Path $ResultsDir 'mutations-workspace.csv') $wrows

    Write-Step 'Synthetic stress and malformed inputs'
    $srows = @()
    $rep = { param([int]$n, [string]$s) ($s * $n) }
    $stress = [ordered]@{
        'empty file' = [byte[]]@()
        'only BOM' = [byte[]]@(0xEF, 0xBB, 0xBF)
        'NUL bytes' = [byte[]](@(0x23, 0x20, 0x54, 0x0A) + @(, 0 * 1000))
        'invalid UTF-8' = [byte[]]@(0x23, 0x20, 0xFF, 0xFE, 0xC3, 0x28, 0x0A)
        'only front matter delimiter' = $Utf8.GetBytes("---`n")
        '20000 sections (2.6 MB)' = $Utf8.GetBytes("# T`n`n" + (& $rep 20000 "## Section`n`nSome text with a [link](#section) and *emphasis*.`n`n* item`n* item`n`n"))
        '1 MB single line' = $Utf8.GetBytes("# T`n`n" + ('word ' * 200000) + "`n")
        '10000 nested block quotes' = $Utf8.GetBytes("# T`n`n" + ('>' * 10000) + " deep`n")
        '5000 nested list levels' = $Utf8.GetBytes("# T`n`n" + ((0..4999 | ForEach-Object { (' ' * (2 * $_)) + "* item`n" }) -join ''))
        '50000 unbalanced backticks' = $Utf8.GetBytes("# T`n`n" + ('`' * 50000) + "`n")
        '10000 emphasis delimiters' = $Utf8.GetBytes("# T`n`n" + ('*a ' * 10000) + ('_b ' * 10000) + "`n")
        '10000 links to missing file' = $Utf8.GetBytes("# T`n`n" + (& $rep 10000 "[x](missing.md) "))
        '10000 nested brackets' = $Utf8.GetBytes("# T`n`n" + ('[' * 10000) + ('](x)' * 10000) + "`n")
        'YAML alias expansion (billion laughs)' = $Utf8.GetBytes("---`na: &a [lol,lol,lol,lol,lol,lol,lol,lol,lol]`nb: &b [*a,*a,*a,*a,*a,*a,*a,*a,*a]`nc: &c [*b,*b,*b,*b,*b,*b,*b,*b,*b]`nd: &d [*c,*c,*c,*c,*c,*c,*c,*c,*c]`ne: &e [*d,*d,*d,*d,*d,*d,*d,*d,*d]`nf: &f [*e,*e,*e,*e,*e,*e,*e,*e,*e]`ng: &g [*f,*f,*f,*f,*f,*f,*f,*f,*f]`nh: &h [*g,*g,*g,*g,*g,*g,*g,*g,*g]`ni: &i [*h,*h,*h,*h,*h,*h,*h,*h,*h]`n---`n# T`n")
        '10000 nested YAML flow sequences' = $Utf8.GetBytes("---`nx: " + ('[' * 10000) + (']' * 10000) + "`n---`n# T`n")
        '100000 YAML keys' = $Utf8.GetBytes("---`n" + ((1..100000 | ForEach-Object { "k${_}: v`n" }) -join '') + "---`n# T`n")
        'heading of 100000 #' = $Utf8.GetBytes(('#' * 100000) + " T`n")
        '200 KB HTML block' = $Utf8.GetBytes("# T`n`n<div>`n" + ('<span id="a">x</span>' * 10000) + "`n</div>`n")
        '5000-column table, 200 rows' = $Utf8.GetBytes("# T`n`n" + ('| a ' * 5000) + "|`n" + ('|---' * 5000) + "|`n" + (& $rep 200 (('| x ' * 5000) + "|`n")))
        'CR-only line endings' = $Utf8.GetBytes("# T`r`r## Context and Problem Statement`r`rText.`r")
    }
    $stressDir = Join-Path $MutationsDir 'stress'
    if (Test-Path -LiteralPath $stressDir) { Remove-Item -LiteralPath $stressDir -Recurse -Force }
    New-Dir $stressDir
    foreach ($k in $stress.Keys) {
        $bytes = [byte[]]$stress[$k]
        $safe = ($k -replace '[^A-Za-z0-9]+', '-').Trim('-')
        $path = Join-Path $stressDir "0001-$safe.md"
        [System.IO.File]::WriteAllBytes($path, $bytes)
        $r = Invoke-Madrguard @('check', $path, '--config', $DefaultConfig, '--root', $stressDir, '-f', 'json')
        $j = $null; try { $j = ConvertFrom-JsonText $r.Stdout } catch { }
        $n = ''; if ($j) { $n = (Get-Diagnostics $j).Count }
        $rules = ''; if ($j) { $rules = ((Get-Diagnostics $j | ForEach-Object { Get-Val $_ 'rule_id' } | Group-Object | ForEach-Object { "$($_.Name)=$($_.Count)" }) -join ';') }
        $failure = ''; if ($j) { $failure = ((@(Get-Val $j 'failures') | Where-Object { $_ } | ForEach-Object { Get-Val $_ 'message' }) -join '; ') }
        $err = ($r.Stderr.Trim() -replace '\s+', ' ')
        $srows += [pscustomobject]@{ input = $k; bytes = $bytes.Length; exit = $r.ExitCode; timed_out = $r.TimedOut; duration_ms = $r.DurationMs; peak_working_set_kb = [math]::Round($r.PeakWorkingSetBytes / 1KB); json_valid = [bool]$j; diagnostics = $n; rules = $rules; failure = $failure; panic = ($r.Stderr -match 'panicked'); stderr = $err.Substring(0, [math]::Min(300, $err.Length)) }
    }
    Write-Csv (Join-Path $ResultsDir 'stress.csv') $srows
}

# --------------------------------------------------------------------------
# Phase: Differential (madrlint 1.1.0 jar on Java 25)
# --------------------------------------------------------------------------
$MadrlintMap = @{
    'MADR01a' = 'MG101'; 'MADR01b' = 'MG102'; 'MADR01c' = 'MG103'; 'MADR01d' = 'MG104'; 'MADR02' = 'MG105'
    'MADR03a' = 'MG106'; 'MADR03b' = 'MG107'; 'MADR04' = 'MG108'; 'MADR05' = 'MG109'; 'MADR06' = 'MG110'
    'MADR07a' = 'MG111'; 'MADR07b' = 'MG111'; 'MADR08a' = 'MG112'; 'MADR08b' = 'MG113'; 'MADR11' = 'MG305'
    'MADR12a' = 'MG301'; 'MADR12b' = 'MG302'; 'MADR12c' = 'MG303'; 'MADR12d' = 'MG304'; 'MADR21' = 'MG2xx'
    'MADR31' = 'MG401'; 'MADR41a' = 'MG503'; 'MADR41b' = 'MG504'; 'MADR42' = 'MG505'; 'MADR43' = 'MG502'; 'MADR44' = 'MG501'
}
# madrguard rules with a madrlint equivalent (MG206, MG402 and MG601 have none).
$ComparableMg = @('MG101', 'MG102', 'MG103', 'MG104', 'MG105', 'MG106', 'MG107', 'MG108', 'MG109', 'MG110', 'MG111', 'MG112', 'MG113',
    'MG201', 'MG202', 'MG203', 'MG204', 'MG205', 'MG301', 'MG302', 'MG303', 'MG304', 'MG401', 'MG501', 'MG502', 'MG503', 'MG504', 'MG505')

function Get-MgGroup([string]$Id) { if ($Id -like 'MG20[1-5]') { return 'MG2xx' } return $Id }

function Invoke-Differential {
    Write-Step 'Differential testing against madrlint'
    if (-not $Java) { throw 'Pass -Java <path to a Java 25 java.exe> (or set MADRLINT_JAVA); madrlint 1.1.0 requires Java 25.' }
    $jver = (Invoke-Tool -FilePath $Java -Arguments @('-version')).Stderr
    if ($jver -notmatch 'version "(2[5-9]|[3-9]\d)') { throw "Java 25 or newer required for madrlint, found: $jver" }
    $dir = Join-Path $ToolsDir 'madrlint'
    New-Dir $dir
    $jar = Join-Path $dir 'madrlint.jar'
    if (-not (Test-Path -LiteralPath $jar)) {
        $r = Invoke-Tool -FilePath 'gh' -Arguments @('release', 'download', $MadrlintVersion, '-R', 'adr/madrlint', '-p', 'madrlint.jar', '-D', $dir) -Timeout 600
        if ($r.ExitCode -ne 0) { throw "madrlint download failed: $($r.Stderr)" }
    }
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $jar).Hash.ToLowerInvariant()
    if ($hash -ne $MadrlintJarSha256) { throw "madrlint.jar checksum mismatch: $hash" }
    $mlVersion = (Invoke-Tool -FilePath $Java -Arguments @('-jar', $jar, '--version')).Stdout.Trim()

    $rows = @(); $perfRows = @(); $exitRows = @()
    foreach ($c in $Corpora) {
        $root = Get-RepoPath $c
        $adrDir = Join-Path $root ($c.adrDir -replace '/', '\')
        $outDir = Join-Path $ResultsDir "madrlint\$($c.id)"
        New-Dir $outDir
        Write-Host "    $($c.id)"
        $mlFindings = New-Object System.Collections.Generic.List[object]
        $adrPrefix = $c.adrDir + '/'
        $parse = {
            param([string]$Text)
            foreach ($line in ($Text -split "`r?`n")) {
                $m = [regex]::Match($line, '^(.*?):(\d+) \[(MADR\w+)\] (.*)$')
                if ($m.Success) {
                    $p = ($m.Groups[1].Value -replace '\\', '/')
                    $idx = $p.IndexOf($adrPrefix); if ($idx -ge 0) { $p = $p.Substring($idx) }
                    [pscustomobject]@{ path = $p; line = [int]$m.Groups[2].Value; rule = $m.Groups[3].Value; message = $m.Groups[4].Value }
                }
            }
        }
        # madrlint checks document rules per file and organization rules per directory.
        foreach ($f in (Get-AdrFiles $c)) {
            $r = Invoke-Tool -FilePath $Java -Arguments @('-jar', $jar, '-n11', '-r', $root, $f.FullName) -WorkingDirectory $root
            Write-Text (Join-Path $outDir "$($f.Name).txt") ($r.Stdout + $r.Stderr)
            foreach ($x in (& $parse ($r.Stdout + "`n" + $r.Stderr))) { $mlFindings.Add($x) }
            $perfRows += [pscustomobject]@{ tool = 'madrlint'; corpus = $c.id; target = $f.Rel; duration_ms = $r.DurationMs; exit = $r.ExitCode }
            $nViolations = [regex]::Match($r.Stdout, '(\d+) violations? detected').Groups[1].Value
            $exitRows += [pscustomobject]@{ corpus = $c.id; target = $f.Rel; violations_reported = $nViolations; exit = $r.ExitCode }
        }
        $r = Invoke-Tool -FilePath $Java -Arguments @('-jar', $jar, '-n11', '-r', $root, $adrDir) -WorkingDirectory $root
        Write-Text (Join-Path $outDir '_directory.txt') ($r.Stdout + $r.Stderr)
        foreach ($x in (& $parse ($r.Stdout + "`n" + $r.Stderr))) { if ($x.rule -like 'MADR4*') { $mlFindings.Add($x) } }
        $perfRows += [pscustomobject]@{ tool = 'madrlint'; corpus = $c.id; target = "$($c.adrDir) (organization rules)"; duration_ms = $r.DurationMs; exit = $r.ExitCode }

        $mg = ConvertFrom-JsonText ([System.IO.File]::ReadAllText((Join-Path $ResultsDir "dir\$($c.id)\json.out")))
        $keys = @{}
        foreach ($x in $mlFindings) {
            $g = $MadrlintMap[$x.rule]; if (-not $g) { $g = "?$($x.rule)" }
            $k = "$($x.path)|$g"; if (-not $keys.ContainsKey($k)) { $keys[$k] = @{ ml = 0; mg = 0; mlLines = @(); mgLines = @(); mlMsg = $x.message; mgMsg = '' } }
            $keys[$k].ml++; $keys[$k].mlLines += $x.line
        }
        foreach ($d in (Get-Diagnostics $mg)) {
            $id = Get-Val $d 'rule_id'
            if ($ComparableMg -notcontains $id) { continue }
            $loc = Get-Val $d 'location'
            $k = "$(Get-Val $loc 'path')|$(Get-MgGroup $id)"
            if (-not $keys.ContainsKey($k)) { $keys[$k] = @{ ml = 0; mg = 0; mlLines = @(); mgLines = @(); mlMsg = ''; mgMsg = '' } }
            $keys[$k].mg++
            $st = Get-Val $loc 'start'; if ($st) { $keys[$k].mgLines += (Get-Val $st 'line') } else { $keys[$k].mgLines += 1 }
            if (-not $keys[$k].mgMsg) { $keys[$k].mgMsg = Get-Val $d 'message' }
        }
        $classOf = @{}; foreach ($f in (Get-AdrFiles $c)) { $classOf[$f.Rel] = $f.Class }
        foreach ($k in ($keys.Keys | Sort-Object)) {
            $v = $keys[$k]; $parts = $k -split '\|'
            $agreement = 'both'
            if ($v.ml -eq 0) { $agreement = 'madrguard only' } elseif ($v.mg -eq 0) { $agreement = 'madrlint only' } elseif ($v.ml -ne $v.mg) { $agreement = 'both (count differs)' }
            $class = $classOf[$parts[0]]; if (-not $class) { $class = 'other' }
            $rows += [pscustomobject]@{ corpus = $c.id; file = $parts[0]; class = $class; rule = $parts[1]; madrlint = $v.ml; madrguard = $v.mg; agreement = $agreement; madrlint_lines = ($v.mlLines -join ' '); madrguard_lines = ($v.mgLines -join ' '); madrlint_message = $v.mlMsg; madrguard_message = $v.mgMsg }
        }
    }
    Write-Csv (Join-Path $ResultsDir 'differential.csv') $rows
    Write-Csv (Join-Path $ResultsDir 'differential-madrlint-exit.csv') $exitRows
    Write-Csv (Join-Path $ResultsDir 'differential-performance.csv') $perfRows
    Write-Json (Join-Path $ResultsDir 'differential-tool.json') ([ordered]@{ tool = 'madrlint'; version = $mlVersion; release = $MadrlintVersion; artifact = 'madrlint.jar'; sha256 = $hash; java = ($jver -split "`n")[0].Trim(); invocation = 'java -jar madrlint.jar -n11 -r <repo> <file> (document rules); java -jar madrlint.jar -n11 -r <repo> <dir> (organization rules)'; network = 'MADR11 disabled with -n11' })
}

# --------------------------------------------------------------------------
# Phase: Regressions (madrlint issue scenarios; fixtures in the report directory)
# --------------------------------------------------------------------------
function Invoke-Regressions {
    Write-Step 'Regression fixtures for known madrlint problems'
    $fixDir = Join-Path $ReportDir 'regression-fixtures'
    $expected = ConvertFrom-JsonText ([System.IO.File]::ReadAllText((Join-Path $fixDir 'expected.json'), $Utf8))
    $jar = Join-Path $ToolsDir 'madrlint\madrlint.jar'
    $rows = @()
    foreach ($fx in $expected) {
        $root = Join-Path $fixDir (Get-Val $fx 'id')
        foreach ($e in @(Get-Val $fx 'expect')) {
            $file = Join-Path $root ((Get-Val $e 'file') -replace '/', '\')
            $mgArgs = @('check', $file, '--config', $DefaultConfig, '--root', $root, '-f', 'json')
            if (Get-Val $e 'check_links') { $mgArgs += '--check-links' }
            $r = Invoke-Madrguard $mgArgs
            $j = $null; try { $j = ConvertFrom-JsonText $r.Stdout } catch { }
            $diags = @(); if ($j) { $diags = Get-Diagnostics $j }
            $ids = @($diags | ForEach-Object { Get-Val $_ 'rule_id' })
            $problems = @()
            foreach ($x in @(Get-Val $e 'present')) { if ($x -and $ids -notcontains $x) { $problems += "missing $x" } }
            foreach ($x in @(Get-Val $e 'absent')) { if ($x -and $ids -contains $x) { $problems += "unexpected $x" } }
            $cnt = Get-Val $e 'count'
            if ($cnt) { foreach ($k in $cnt.Keys) { $n = @($ids | Where-Object { $_ -eq $k }).Count; if ($n -ne [int]$cnt[$k]) { $problems += "$k count $n, expected $($cnt[$k])" } } }
            $ex = Get-Val $e 'exit'; if ($null -ne $ex -and $r.ExitCode -ne [int]$ex) { $problems += "exit $($r.ExitCode), expected $ex" }
            $skipped = ''; if ($j) { $skipped = ((@(Get-Val $j 'skipped') | Where-Object { $_ } | ForEach-Object { "$(Get-Val $_ 'rule_id'): $(Get-Val $_ 'reason')" }) -join '; ') }
            $ml = ''; $mlExit = ''
            if ($Java -and (Test-Path -LiteralPath $jar) -and -not (Get-Val $e 'check_links')) {
                $m = Invoke-Tool -FilePath $Java -Arguments @('-jar', $jar, '-n11', '-r', $root, $file) -WorkingDirectory $root
                $ml = (@([regex]::Matches($m.Stdout, '\[(MADR\w+)\]') | ForEach-Object { $_.Groups[1].Value }) -join ' ')
                $mlExit = $m.ExitCode
            }
            $rows += [pscustomobject]@{
                fixture = (Get-Val $fx 'id'); scenario = (Get-Val $fx 'scenario'); file = (Get-Val $e 'file')
                expected_present = (@(Get-Val $e 'present') -join ' '); expected_absent = (@(Get-Val $e 'absent') -join ' ')
                madrguard_exit = $r.ExitCode; madrguard_rules = ($ids -join ' ')
                madrguard_messages = (($diags | ForEach-Object { "$(Get-Val $_ 'rule_id'): $(Get-Val $_ 'message')" }) -join ' || ')
                madrguard_skipped = $skipped
                result = $(if ($problems.Count) { 'FAIL: ' + ($problems -join '; ') } else { 'pass' })
                madrlint_1_1_0_rules = $ml; madrlint_exit = $mlExit
            }
        }
    }
    Write-Csv (Join-Path $ResultsDir 'regressions.csv') $rows
    Copy-Item (Join-Path $ResultsDir 'regressions.csv') (Join-Path $ReportDir 'regression-results.csv') -Force
}

# --------------------------------------------------------------------------
# Phase: Summary
# --------------------------------------------------------------------------
function Invoke-Summary {
    Write-Step 'Aggregate results'
    New-Dir $ReportDir
    $envInfo = ConvertFrom-JsonText ([System.IO.File]::ReadAllText((Join-Path $ManifestsDir 'environment.json')))
    Copy-Item (Join-Path $ManifestsDir 'corpus-manifest.json') (Join-Path $ReportDir 'corpus-manifest.json') -Force

    $fileRows = @(Import-Csv (Join-Path $ResultsDir 'mode-a-files.csv'))
    $ruleRows = @(); $perRepo = @()
    foreach ($c in $Corpora) {
        $rep = ConvertFrom-JsonText ([System.IO.File]::ReadAllText((Join-Path $ResultsDir "dir\$($c.id)\json.out")))
        $diags = Get-Diagnostics $rep
        $files = @(Get-AdrFiles $c)
        $classOf = @{}; foreach ($f in $files) { $classOf[$f.Rel] = $f.Class }
        $counts = @{}
        foreach ($d in $diags) {
            $id = Get-Val $d 'rule_id'; $p = Get-Val (Get-Val $d 'location') 'path'
            $cls = $classOf[$p]; if (-not $cls) { $cls = 'other-file' }
            $k = "$id|$cls"; if (-not $counts.ContainsKey($k)) { $counts[$k] = @{ n = 0; docs = @{} } }
            $counts[$k].n++; $counts[$k].docs[$p] = 1
        }
        foreach ($k in $counts.Keys) {
            $parts = $k -split '\|'
            $ruleRows += [pscustomobject]@{ corpus = $c.id; role = $c.role; rule = $parts[0]; file_class = $parts[1]; diagnostics = $counts[$k].n; documents = $counts[$k].docs.Count }
        }
        $adrRows = @($fileRows | Where-Object { $_.corpus -eq $c.id -and $_.class -eq 'adr' })
        $sum = Get-Val $rep 'summary'
        $perRepo += [ordered]@{
            corpus = $c.id; role = $c.role; commit = $c.sha
            markdown_files = $files.Count; genuine_adrs = @($files | Where-Object { $_.Class -eq 'adr' }).Count
            directory_run = [ordered]@{
                documents_checked = Get-Val $rep 'documents_checked'; diagnostics = $diags.Count
                errors = Get-Val $sum 'errors'; warnings = Get-Val $sum 'warnings'
                diagnostics_on_genuine_adrs = @($diags | Where-Object { $classOf[(Get-Val (Get-Val $_ 'location') 'path')] -eq 'adr' }).Count
            }
            genuine_adrs_without_findings = @($adrRows | Where-Object { [int]$_.diagnostics -eq 0 }).Count
            genuine_adrs_without_findings_ignoring_style = @($adrRows | Where-Object { @(($_.by_rule -split ';') | Where-Object { $_ -and $_ -notmatch '^MG4' }).Count -eq 0 }).Count
            individual_runs = @($fileRows | Where-Object { $_.corpus -eq $c.id }).Count
            individual_exit_mismatches = @($fileRows | Where-Object { $_.corpus -eq $c.id -and $_.exit -ne $_.expected_exit }).Count
            crashes = @($fileRows | Where-Object { $_.corpus -eq $c.id -and $_.crashed -eq 'True' }).Count
            timeouts = @($fileRows | Where-Object { $_.corpus -eq $c.id -and $_.timed_out -eq 'True' }).Count
        }
    }
    Write-Csv (Join-Path $ReportDir 'rule-statistics.csv') ($ruleRows | Sort-Object corpus, rule, file_class)

    $perf = @(Import-Csv (Join-Path $ResultsDir 'performance-raw.csv'))
    $perfSummary = @()
    foreach ($g in ($perf | Group-Object corpus, kind)) {
        $vals = [double[]]@($g.Group | ForEach-Object { [double]$_.duration_ms })
        $mem = [double[]]@($g.Group | ForEach-Object { [double]$_.peak_working_set_kb })
        $s = Get-Stats $vals
        $docs = [double]($g.Group[0].documents)
        $perfSummary += [pscustomobject]@{
            corpus = $g.Group[0].corpus; kind = $g.Group[0].kind; runs = $s.count; documents_per_run = $g.Group[0].documents
            min_ms = $s.min_ms; median_ms = $s.median_ms; p95_ms = $s.p95_ms; max_ms = $s.max_ms
            documents_per_second_median = $(if ($docs -gt 0 -and $s.median_ms) { [math]::Round($docs / ($s.median_ms / 1000), 1) } else { '' })
            peak_working_set_kb_max = ($mem | Measure-Object -Maximum).Maximum
            timeouts = @($g.Group | Where-Object { $_.timed_out -eq 'True' }).Count
        }
    }
    if (Test-Path (Join-Path $ResultsDir 'differential-performance.csv')) {
        $dp = @(Import-Csv (Join-Path $ResultsDir 'differential-performance.csv') | Where-Object { $_.target -notlike '*organization rules*' })
        $s = Get-Stats ([double[]]@($dp | ForEach-Object { [double]$_.duration_ms }))
        $perfSummary += [pscustomobject]@{ corpus = 'all'; kind = 'madrlint 1.1.0 jar, document (comparison)'; runs = $s.count; documents_per_run = 1; min_ms = $s.min_ms; median_ms = $s.median_ms; p95_ms = $s.p95_ms; max_ms = $s.max_ms; documents_per_second_median = $(if ($s.median_ms) { [math]::Round(1000 / $s.median_ms, 1) } else { '' }); peak_working_set_kb_max = ''; timeouts = '' }
    }
    Write-Csv (Join-Path $ReportDir 'performance.csv') $perfSummary

    $docTimes = [double[]]@($perf | Where-Object { $_.kind -eq 'document' } | ForEach-Object { [double]$_.duration_ms })
    $checks = @(Import-Csv (Join-Path $ResultsDir 'mode-c-checks.csv'))
    $profiles = @(Import-Csv (Join-Path $ResultsDir 'mode-d-profiles.csv'))
    $det = @(Import-Csv (Join-Path $ResultsDir 'mode-e-determinism.csv'))
    $mut = @(Import-Csv (Join-Path $ResultsDir 'mutations.csv'))
    $wmut = @(Import-Csv (Join-Path $ResultsDir 'mutations-workspace.csv'))
    $stress = @(Import-Csv (Join-Path $ResultsDir 'stress.csv'))
    $loc = @(Import-Csv (Join-Path $ResultsDir 'location-problems.csv'))
    $ab = @(Import-Csv (Join-Path $ResultsDir 'mode-a-vs-b.csv'))
    $diff = @(); if (Test-Path (Join-Path $ResultsDir 'differential.csv')) { $diff = @(Import-Csv (Join-Path $ResultsDir 'differential.csv')) }
    $real = @($perRepo | Where-Object { $_.role -eq 'real-world' })
    $summary = [ordered]@{
        generated = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
        environment = $envInfo
        corpus = [ordered]@{
            repositories = $Corpora.Count; real_world_repositories = $real.Count
            genuine_adrs_real_world = ($real | ForEach-Object { $_.genuine_adrs } | Measure-Object -Sum).Sum
            markdown_files_all = ($perRepo | ForEach-Object { $_.markdown_files } | Measure-Object -Sum).Sum
        }
        totals = [ordered]@{
            diagnostics_directory_runs_all_files = ($perRepo | ForEach-Object { $_.directory_run.diagnostics } | Measure-Object -Sum).Sum
            diagnostics_on_genuine_real_world_adrs = ($real | ForEach-Object { $_.directory_run.diagnostics_on_genuine_adrs } | Measure-Object -Sum).Sum
            individual_invocations = $fileRows.Count
            individual_crashes = @($fileRows | Where-Object { $_.crashed -eq 'True' }).Count
            individual_timeouts = @($fileRows | Where-Object { $_.timed_out -eq 'True' }).Count
            individual_operational_failures = @($fileRows | Where-Object { $_.exit -eq '2' }).Count
            individual_exit_code_mismatches = @($fileRows | Where-Object { $_.exit -ne $_.expected_exit }).Count
            output_checks = $checks.Count; output_checks_failed = @($checks | Where-Object { $_.passed -ne 'True' }).Count
            location_problems = $loc.Count
            mode_a_vs_b_differences = $ab.Count
            profile_cases = $profiles.Count; profile_cases_failed = @($profiles | Where-Object { $_.passed -ne 'True' }).Count
            determinism_comparisons = $det.Count; determinism_differences = @($det | Where-Object { $_.identical -ne 'True' }).Count
            mutations_applied = @($mut | Where-Object { $_.applicable -eq 'True' }).Count
            mutation_outcomes = @($mut | Where-Object { $_.applicable -eq 'True' } | Group-Object outcome | ForEach-Object { [ordered]@{ outcome = $_.Name; count = $_.Count } })
            workspace_mutation_outcomes = @($wmut | Group-Object outcome | ForEach-Object { [ordered]@{ outcome = $_.Name; count = $_.Count } })
            stress_inputs = $stress.Count; stress_timeouts = @($stress | Where-Object { $_.timed_out -eq 'True' }).Count
            stress_panics = @($stress | Where-Object { $_.panic -eq 'True' }).Count
            differential_pairs = $diff.Count
            differential_agreement = @($diff | Group-Object agreement | ForEach-Object { [ordered]@{ agreement = $_.Name; count = $_.Count } })
        }
        per_document_timing = Get-Stats $docTimes
        repositories = $perRepo
    }
    Write-Json (Join-Path $ReportDir 'results-summary.json') $summary
    Write-Host "Report data written to $ReportDir"
}

# --------------------------------------------------------------------------
$all = $Phase -contains 'All'
New-Dir $WorkDir; New-Dir $ResultsDir; New-Dir $LogsDir; New-Dir $ManifestsDir
if (-not (Test-Path -LiteralPath $DefaultConfig)) {
    Write-Text $DefaultConfig "# Empty configuration: madrguard built-in defaults (profile madr-4, all rules, no network).`n"
}
if ($all -or $Phase -contains 'Acquire') { Invoke-Acquire }
if ($all -or $Phase -contains 'Environment') { Invoke-Environment }
if (-not (Test-Path -LiteralPath $Exe)) { throw "release binary not found: $Exe (run cargo build --workspace --release)" }
if ($all -or $Phase -contains 'Run') { Invoke-Run }
if ($all -or $Phase -contains 'Profiles') { Invoke-Profiles }
if ($all -or $Phase -contains 'Determinism') { Invoke-Determinism }
if ($all -or $Phase -contains 'Performance') { Invoke-Performance }
if ($all -or $Phase -contains 'Mutations') { Invoke-Mutations }
if ($all -or $Phase -contains 'Differential') { Invoke-Differential }
if ($all -or $Phase -contains 'Regressions') { Invoke-Regressions }
if ($all -or $Phase -contains 'Summary') { Invoke-Summary }
