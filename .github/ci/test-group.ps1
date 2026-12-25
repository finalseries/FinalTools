# Runs the headless tests of one CI group: one build, then the test programs side by side.
#
# `cargo test` builds every test program of the selection and then runs them one after another. Most of a
# group's test time is one or two slow programs, so this script builds the same programs with one
# `cargo test --no-run`, then runs each program through its own `cargo test ... --test <name>` (so the program
# gets cargo's working directory and environment, and nothing is rebuilt), several at a time.
#
# The tests that use the private window station (ft-clip-win's kit, ft-screenshot's kit) share one station per
# logon session, so the programs of those packages run one at a time, in one lane, unless the program is named
# in -Independent. Everything else runs in the parallel lane.
#
# Exits non-zero when the build or any program fails. The output of every program is printed, each in a
# collapsible group, and a table of durations ends the log.
[CmdletBinding()]
param(
    # Each entry is the argument string of one `cargo test` build, for example
    # '-p ft-launcher-core -p ft-launcher-win' or '-p finaltools --bin finaltools --test version_resource'.
    # The package part (-p, --workspace, --exclude) is reused to run each program; the target part
    # (--lib, --bin, --test) only limits what is built.
    [Parameter(Mandatory)] [string[]] $Builds,
    # Arguments after `--`, handed to every test program (for example --skip <test>).
    [string[]] $TestArgs = @(),
    # How many programs of the parallel lane run at once.
    [int] $Parallel = 4,
    # Packages whose tests share the private window station or watch the operator's clipboard: their programs,
    # and a `--lib` run that includes them, run one at a time.
    [string[]] $SerialPackages = @(),
    # "package/target" entries of those packages that do not use the station and may run in the parallel lane.
    [string[]] $Independent = @(),
    # "package/target" entries started first in the parallel lane (the slowest ones), in this order.
    [string[]] $First = @()
)

$ErrorActionPreference = 'Stop'
$started = Get-Date

function Split-Args([string] $s) {
    return @($s -split '\s+' | Where-Object { $_ -ne '' })
}

# The package selection of a build: -p/--package <x>, --workspace, --exclude <x>, --all.
function Select-PackageArgs([string[]] $words) {
    $out = @()
    for ($i = 0; $i -lt $words.Count; $i++) {
        switch -Regex ($words[$i]) {
            '^(-p|--package|--exclude)$' { $out += $words[$i]; $out += $words[$i + 1]; $i++ }
            '^(--workspace|--all)$'      { $out += $words[$i] }
            '^(--lib|--bins|--tests|--doc|--all-targets)$' { }
            '^(--bin|--test)$'           { $i++ }
            default                      { $out += $words[$i] }   # --locked and the like
        }
    }
    return $out
}

# --- 1. Build. One `cargo test --no-run` per build string; the JSON names every test program. ---
$metadata = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
$nameOfManifest = @{}
foreach ($p in $metadata.packages) { $nameOfManifest[$p.manifest_path] = $p.name }

# Key "kind name <package args>" -> task. Two packages of one build can share a `--test <name>`: cargo then runs both
# programs in that one task, as it does today.
$byKey = [ordered]@{}
function Add-Task([string] $kind, [string] $name, [string[]] $pkgArgs, [string] $pkg, [long] $size) {
    $targetArgs = switch ($kind) { 'lib' { @('--lib') } 'doc' { @('--doc') } default { @("--$kind", $name) } }
    $key = "$kind $name $($pkgArgs -join ' ')"
    if (-not $byKey.Contains($key)) {
        $byKey[$key] = [pscustomobject]@{ Kind = $kind; Name = $name; Args = $pkgArgs + $targetArgs; Packages = @(); Size = 0 }
    }
    $t = $byKey[$key]
    if ($pkg -and $t.Packages -notcontains $pkg) { $t.Packages += $pkg }
    $t.Size += $size
}

foreach ($build in $Builds) {
    $words = Split-Args $build
    $pkgArgs = Select-PackageArgs $words
    Write-Host "build: cargo test --locked --no-run $($words -join ' ')"
    $lines = cargo test --locked --no-run --message-format=json-render-diagnostics @words
    if ($LASTEXITCODE -ne 0) { Write-Host "::error::the build of '$build' failed"; exit 1 }
    foreach ($line in $lines) {
        if (-not "$line".StartsWith('{')) { continue }
        $m = $line | ConvertFrom-Json
        if ($m.reason -ne 'compiler-artifact' -or -not $m.profile.test -or -not $m.executable) { continue }
        $pkg = $nameOfManifest[$m.manifest_path]
        if (-not $pkg) { continue }      # not a workspace member
        $kind = $m.target.kind[0]
        $size = (Get-Item $m.executable).Length
        if ($kind -eq 'bin' -or $kind -eq 'test') {
            Add-Task $kind $m.target.name $pkgArgs $pkg $size
        } else {
            # A library's unit tests. `--lib` names the libraries of every selected package: one task per build.
            Add-Task 'lib' '' $pkgArgs $pkg $size
        }
    }
    # Doc-tests, as `cargo test` runs them after the programs, unless the build names its targets.
    if (($words -notcontains '--bin') -and ($words -notcontains '--test') -and ($words -notcontains '--lib')) {
        Add-Task 'doc' '' $pkgArgs '' 0
    }
}
$tasks = @($byKey.Values)
if ($tasks.Count -eq 0) { Write-Host "::error::no test program was built"; exit 1 }

# --- 2. Lanes. ---
foreach ($t in $tasks) {
    $label = switch ($t.Kind) {
        'lib' { "lib ($($t.Packages.Count) packages)" }
        'doc' { "doc-tests ($($t.Args -join ' '))" }
        default { "$($t.Packages -join '+')/$($t.Name)" }
    }
    # A program of a station package, or a `--lib` run that includes one (its unit tests may use the operator's
    # clipboard, whose sequence number the station tests' parents watch), runs in the serial lane.
    $onStation = @($t.Packages | Where-Object { $SerialPackages -contains $_ }).Count -gt 0
    $serial = $onStation -and ($t.Kind -ne 'doc') -and ($Independent -notcontains $label)
    $rank = [array]::IndexOf($First, $label)
    $t | Add-Member -NotePropertyName Label -NotePropertyValue $label
    $t | Add-Member -NotePropertyName Lane -NotePropertyValue $(if ($serial) { 'serial' } else { 'parallel' })
    $t | Add-Member -NotePropertyName Rank -NotePropertyValue $(if ($rank -ge 0) { $rank } else { $First.Count })
}
$serialQueue = [System.Collections.Generic.Queue[object]]::new()
foreach ($t in @($tasks | Where-Object Lane -eq 'serial')) { $serialQueue.Enqueue($t) }
$parallelQueue = [System.Collections.Generic.Queue[object]]::new()
foreach ($t in @($tasks | Where-Object Lane -eq 'parallel' | Sort-Object Rank, @{ Expression = 'Size'; Descending = $true })) { $parallelQueue.Enqueue($t) }
Write-Host "programs: $($tasks.Count) ($($serialQueue.Count) in the serial lane, $($parallelQueue.Count) in the parallel lane, $Parallel at a time)"
Write-Host "build took $([int]((Get-Date) - $started).TotalSeconds)s"

# --- 3. Run. ---
$logDir = Join-Path ([System.IO.Path]::GetTempPath()) "ft-ci-tests-$PID"
New-Item -ItemType Directory -Force $logDir | Out-Null
$running = @()
$done = @()
$order = 0

function Start-Task($t) {
    $script:order++
    $n = $script:order
    $cargoArgs = @('test', '--locked', '--no-fail-fast') + $t.Args
    if ($TestArgs.Count -gt 0) { $cargoArgs += '--'; $cargoArgs += $TestArgs }
    $out = Join-Path $logDir "$n.out"
    $err = Join-Path $logDir "$n.err"
    $p = Start-Process -FilePath 'cargo' -ArgumentList $cargoArgs -NoNewWindow -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
    $null = $p.Handle    # so that ExitCode is kept after the exit
    return [pscustomobject]@{ Task = $t; Lane = $t.Lane; Process = $p; Out = $out; Err = $err; Started = Get-Date; Command = "cargo $($cargoArgs -join ' ')" }
}

while ($serialQueue.Count -gt 0 -or $parallelQueue.Count -gt 0 -or $running.Count -gt 0) {
    if (@($running | Where-Object Lane -eq 'serial').Count -eq 0 -and $serialQueue.Count -gt 0) {
        $running += Start-Task $serialQueue.Dequeue()
    }
    while ($parallelQueue.Count -gt 0 -and @($running | Where-Object Lane -eq 'parallel').Count -lt $Parallel) {
        $running += Start-Task $parallelQueue.Dequeue()
    }
    Start-Sleep -Milliseconds 250
    $still = @()
    foreach ($r in $running) {
        if ($r.Process.HasExited) {
            $r | Add-Member -NotePropertyName Seconds -NotePropertyValue ([math]::Round(((Get-Date) - $r.Started).TotalSeconds, 1))
            $r | Add-Member -NotePropertyName ExitCode -NotePropertyValue $r.Process.ExitCode
            $done += $r
        } else {
            $still += $r
        }
    }
    $running = $still
}

# --- 4. Report. ---
$failed = 0
$passed = 0; $failedTests = 0; $ignored = 0; $filtered = 0
foreach ($r in $done) {
    $status = if ($r.ExitCode -eq 0) { 'ok' } else { "FAILED (exit $($r.ExitCode))" }
    Write-Host "::group::$($r.Task.Label) [$($r.Lane)] $($r.Seconds)s $status"
    Write-Host $r.Command
    Get-Content $r.Err | ForEach-Object { Write-Host $_ }
    Get-Content $r.Out | ForEach-Object {
        Write-Host $_
        if ($_ -match '^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out') {
            $passed += [int]$Matches[1]; $failedTests += [int]$Matches[2]; $ignored += [int]$Matches[3]; $filtered += [int]$Matches[4]
        }
    }
    Write-Host "::endgroup::"
    if ($r.ExitCode -ne 0) { $failed++; Write-Host "::error::$($r.Task.Label) failed (exit $($r.ExitCode))" }
}
Write-Host ""
Write-Host "program durations:"
$done | Sort-Object -Property Seconds -Descending | ForEach-Object { Write-Host ("  {0,7}s  {1,-8} {2}" -f $_.Seconds, $_.Lane, $_.Task.Label) }
Write-Host ("tests: {0} passed; {1} failed; {2} ignored; {3} filtered out; {4} programs; {5} failed programs" -f $passed, $failedTests, $ignored, $filtered, $done.Count, $failed)
Write-Host "total $([int]((Get-Date) - $started).TotalSeconds)s"
Remove-Item -Recurse -Force $logDir -ErrorAction SilentlyContinue
if ($failed -gt 0) { exit 1 }
