# Runs the headless tests of one CI shard: one build, then the chosen test programs one after another.
#
# `cargo test` builds every test program of a selection and runs them all. A shard runs only some of them (-Only),
# or all but some (-Except), so that the slow programs of one crate can go to different machines without naming
# every program: a new test file falls into the "-Except" shard of its crate. The programs are built with one
# `cargo test --no-run`, then each runs through its own `cargo test ... --test <name>`, which gives it cargo's working
# directory and environment and rebuilds nothing. The programs run one at a time, as `cargo test` runs them.
#
# Exits non-zero when a build or any program fails. A build that fails does not stop the others: their programs
# still run, so one run shows every failure, as `--no-fail-fast` does within a build. Every program's output is
# printed, each in a collapsible group, and a table of durations and the total of the test results end the log.
[CmdletBinding()]
param(
    # Each entry is the argument string of one `cargo test` build, for example
    # '-p ft-launcher-core -p ft-launcher-win' or '-p finaltools --bin finaltools --test version_resource'.
    # The package part (-p, --workspace, --exclude) is reused to run each program, so that cargo resolves the same
    # features and rebuilds nothing; the target part (--lib, --bin, --test) only limits what is built.
    [Parameter(Mandatory)] [string[]] $Builds,
    # Arguments after `--`, handed to every test program (for example --skip <test>).
    [string[]] $TestArgs = @(),
    # Run only these programs ("package/target"; the unit tests of a build are "lib", its doc-tests "doc"), or all
    # but these. A name that matches no program is an error, so a renamed test file is noticed.
    [string[]] $Only = @(),
    [string[]] $Except = @()
)

$ErrorActionPreference = 'Continue'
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
            '^(--lib|--bins|--tests|--examples|--benches|--doc|--all-targets)$' { }
            '^(--bin|--test|--example|--bench)$' { $i++ }
            default                      { $out += $words[$i] }   # --locked and the like
        }
    }
    return $out
}

# The names of the workspace members a package selection (from Select-PackageArgs) covers: those named with -p,
# otherwise every member not excluded.
function Select-Packages([string[]] $pkgArgs, [string[]] $members) {
    $named = @()
    $excluded = @()
    for ($i = 0; $i -lt $pkgArgs.Count; $i++) {
        switch -Regex ($pkgArgs[$i]) {
            '^(-p|--package)$' { $named += $pkgArgs[$i + 1]; $i++ }
            '^--exclude$'      { $excluded += $pkgArgs[$i + 1]; $i++ }
        }
    }
    if ($named.Count -gt 0) { return $named }
    return @($members | Where-Object { $excluded -notcontains $_ })
}

# How a test program of this target kind is run: by name (--bin, --test, --example, --bench), or as the unit
# tests of a library (--lib, for every library kind and proc-macro). '' for a kind that has no test program.
function Get-Kind([string] $kind) {
    switch -Regex ($kind) {
        '^(bin|test|example|bench)$' { return $kind }
        '^(lib|rlib|dylib|cdylib|staticlib|proc-macro)$' { return 'lib' }
        default { return '' }
    }
}

# --- 1. Build. One `cargo test --no-run` per build string; its JSON names every test program. ---
$metadata = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { Write-Host "::error::cargo metadata failed"; exit 1 }
$nameOfManifest = @{}
$members = @()
# "package|kind|name" of every target that can have a test program (name '' for a library), built or not;
# case-sensitive, as cargo's names are.
$targets = [hashtable]::new([System.StringComparer]::Ordinal)
foreach ($p in $metadata.packages) {
    $nameOfManifest[$p.manifest_path] = $p.name
    $members += $p.name
    foreach ($target in $p.targets) {
        $kind = Get-Kind $target.kind[0]
        if ($kind -eq 'lib') { $targets["$($p.name)|lib|"] = $true }
        elseif ($kind) { $targets["$($p.name)|$kind|$($target.name)"] = $true }
    }
}

# Key "kind name <package args>" -> program. Two packages of one build can share a `--test <name>`: cargo then runs
# both programs in that one step, as `cargo test` does. Cargo's names are case-sensitive, so the keys are too.
$byKey = [System.Collections.Specialized.OrderedDictionary]::new([System.StringComparer]::Ordinal)
$failedBuilds = @()
function Add-Program([string] $kind, [string] $name, [string] $build, [string[]] $pkgArgs, [string[]] $selected, [string] $pkg) {
    $targetArgs = switch ($kind) { 'lib' { @('--lib') } 'doc' { @('--doc') } default { @("--$kind", $name) } }
    $key = "$kind $name $($pkgArgs -join ' ')"
    if (-not $byKey.Contains($key)) {
        $byKey[$key] = [pscustomobject]@{
            Kind = $kind; Name = $name; Build = $build; Args = $pkgArgs + $targetArgs; Selected = $selected
            Packages = @(); Label = ''
        }
    }
    $t = $byKey[$key]
    if ($pkg -and $t.Packages -notcontains $pkg) { $t.Packages += $pkg }
}

foreach ($build in $Builds) {
    $words = @(Split-Args $build)   # @(): one word would otherwise come back as a string, which a splat spells out
    $pkgArgs = @(Select-PackageArgs $words)
    $selected = @(Select-Packages $pkgArgs $members)
    Write-Host "build: cargo test --locked --no-run $($words -join ' ')"
    $lines = cargo test --locked --no-run --message-format=json-render-diagnostics @words
    if ($LASTEXITCODE -ne 0) { Write-Host "::error::the build of '$build' failed"; $failedBuilds += $build; continue }
    foreach ($line in $lines) {
        if (-not "$line".StartsWith('{')) { continue }
        $m = $line | ConvertFrom-Json
        if ($m.reason -ne 'compiler-artifact' -or -not $m.profile.test -or -not $m.executable) { continue }
        $pkg = $nameOfManifest[$m.manifest_path]
        if (-not $pkg) { continue }      # not a workspace member
        $kind = Get-Kind $m.target.kind[0]
        if (-not $kind) { Write-Host "::error::test program $($m.target.name) of $pkg has the unknown target kind '$($m.target.kind[0])'"; exit 1 }
        # A library's unit tests run as `--lib`, which names the libraries of every selected package: one step per build.
        Add-Program $kind $(if ($kind -eq 'lib') { '' } else { $m.target.name }) $build $pkgArgs $selected $pkg
    }
    # Doc-tests, as `cargo test` runs them after the programs, unless the build names its targets.
    if (@($words | Where-Object { $_ -match '^--(bin|test|lib|example|bench)s?$' }).Count -eq 0) {
        Add-Program 'doc' '' $build $pkgArgs $selected ''
    }
}
$programs = @($byKey.Values)
foreach ($t in $programs) {
    $t.Label = switch ($t.Kind) {
        'lib' { 'lib' }
        'doc' { 'doc' }
        default { "$($t.Packages -join '+')/$($t.Name)" }
    }
}

# A program cannot run on its own when another selected package has a target of its kind and name that the build
# did not turn into a program (`test = false`, `required-features` not enabled): `cargo test` leaves such a target
# out, but the explicit `--lib` or `--test <name>` would build and run it or fail on it. Naming only the packages
# that have the program would change cargo's feature resolution (a feature that another selected package turns on
# would be off, and a test behind it would be skipped), so such a build runs whole instead, as `cargo test` runs
# it, with every one of its programs in that one step. A build that is split with -Only/-Except cannot do that,
# and the job fails with the reason. Neither occurs in this workspace today.
$whole = [hashtable]::new([System.StringComparer]::Ordinal)
foreach ($t in $programs) {
    $others = @($t.Selected | Where-Object { $t.Packages -notcontains $_ -and $targets.ContainsKey("$_|$($t.Kind)|$($t.Name)") })
    if ($others.Count -gt 0) {
        Write-Host "$($t.Label): the build '$($t.Build)' made no such program for $($others -join ', '), so it cannot run on its own"
        $whole[$t.Build] = $true
    }
}
if ($whole.Count -gt 0) {
    if ($Only.Count + $Except.Count -gt 0) {
        Write-Host "::error::a build with such a program cannot be split with -Only or -Except; give it a job of its own or name the programs by build"
        exit 1
    }
    $programs = @($programs | Where-Object { -not $whole.ContainsKey($_.Build) }) + @(foreach ($b in $whole.Keys) {
        Write-Host "the build '$b' runs whole, as cargo test runs it"
        [pscustomobject]@{ Kind = 'all'; Name = ''; Build = $b; Args = @(Split-Args $b); Selected = @(); Packages = @(); Label = "all of '$b'" }
    })
}
Write-Host "built: $(($programs | ForEach-Object Label) -join ', ')"
Write-Host "build took $([int]((Get-Date) - $started).TotalSeconds)s"

# --- 2. Choose. A name that matches nothing is an error, unless a build failed and so may have lost it. ---
foreach ($o in $Only + $Except) {
    if (@($programs | Where-Object Label -eq $o).Count -eq 0) {
        if ($failedBuilds.Count -eq 0) { Write-Host "::error::no test program is called $o"; exit 1 }
        Write-Host "::warning::no test program is called $o (a build failed)"
    }
}
if ($Only.Count -gt 0) { $programs = @($programs | Where-Object { $Only -contains $_.Label }) }
if ($Except.Count -gt 0) { $programs = @($programs | Where-Object { $Except -notcontains $_.Label }) }
if ($programs.Count -eq 0 -and $failedBuilds.Count -eq 0) { Write-Host "::error::no test program is left to run"; exit 1 }

# --- 3. Run, one after another. ---
$results = @()
$passed = 0; $failedTests = 0; $ignored = 0; $filtered = 0
foreach ($t in $programs) {
    $cargoArgs = @('test', '--locked', '--no-fail-fast') + $t.Args
    if ($TestArgs.Count -gt 0) { $cargoArgs += '--'; $cargoArgs += $TestArgs }
    Write-Host "::group::$($t.Label)"
    Write-Host "cargo $($cargoArgs -join ' ')"
    $t0 = Get-Date
    & cargo @cargoArgs 2>&1 | ForEach-Object {
        $line = "$_"
        Write-Host $line
        if ($line -match '^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out') {
            $passed += [int]$Matches[1]; $failedTests += [int]$Matches[2]; $ignored += [int]$Matches[3]; $filtered += [int]$Matches[4]
        }
    }
    $code = $LASTEXITCODE
    $seconds = [math]::Round(((Get-Date) - $t0).TotalSeconds, 1)
    Write-Host "::endgroup::"
    if ($code -ne 0) { Write-Host "::error::$($t.Label) failed (exit $code)" }
    $results += [pscustomobject]@{ Label = $t.Label; Seconds = $seconds; ExitCode = $code }
}

# --- 4. Report. ---
Write-Host ""
Write-Host "program durations:"
$results | Sort-Object -Property Seconds -Descending | ForEach-Object { Write-Host ("  {0,7}s  {1}{2}" -f $_.Seconds, $_.Label, $(if ($_.ExitCode -ne 0) { "  FAILED (exit $($_.ExitCode))" } else { '' })) }
$failed = @($results | Where-Object ExitCode -ne 0).Count
Write-Host ("tests: {0} passed; {1} failed; {2} ignored; {3} filtered out; {4} programs; {5} failed programs; {6} failed builds" -f $passed, $failedTests, $ignored, $filtered, $results.Count, $failed, $failedBuilds.Count)
Write-Host "total $([int]((Get-Date) - $started).TotalSeconds)s"
if ($failed -gt 0 -or $failedBuilds.Count -gt 0) { exit 1 }
exit 0
