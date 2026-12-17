# Builds a FinalTools release on this machine: the release launcher, the installer, and the checksum file. Publishes
# nothing unless -Publish is given; the owner runs that step (it needs the owner's `gh` login).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 [-SkipTests] [-SkipTagCheck] [-OutDir <folder>]
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Publish -Notes <release notes file>
#
# Steps, each stopping the script on failure:
#   1. the working tree is clean; the version is read from Cargo.toml ([package] version);
#   2. the tag v<version> points at HEAD, exists on finalseries/FinalTools, and the commit it names there (the peeled
#      tag) is HEAD. -SkipTagCheck skips this for a local dry run; it is refused together with -Publish;
#   3. `cargo build --release --offline --locked` (no network, the lockfile as committed); the executable is the one
#      cargo reports for the `finaltools` bin in that build (--message-format=json), wherever the target folder is;
#   4. unless -SkipTests: the launcher binary's own tests (src\gate.rs tripwires) and the pure crates' tests, offline;
#   5. the launcher's version resource reads back as <version>;
#   6. Inno Setup (ISCC.exe: $env:FINALTOOLS_ISCC, then its uninstall entry's InstallLocation under HKCU and HKLM,
#      then the default user and machine folders) compiles installer\FinalTools.iss into
#      <OutDir>\FinalTools-<version>-Setup.exe, with the brand icon decoded from assets\brand\app-icon.ico.b64;
#   7. <OutDir>\SHA256SUMS.txt (sha256sum format), and the installer's version resource reads back as <version>;
#   8. with -Publish: `gh release create v<version> <installer> <checksums> -R finalseries/FinalTools --verify-tag
#      --title --notes-file`.
# Without -Publish the script prints that command and ends. Nothing here writes the clipboard.
[CmdletBinding()]
param(
  [switch]$Publish,
  [string]$Notes,
  [switch]$SkipTests,
  [switch]$SkipTagCheck,
  [string]$OutDir = "target\installer"
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Repo = 'finalseries/FinalTools'
$RemoteUrl = "https://github.com/$Repo.git"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Invoke-Checked([string]$what, [scriptblock]$run) {
  Write-Host "== $what"
  & $run
  if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)" }
}

function Get-CargoVersion {
  $inPackage = $false
  foreach ($line in Get-Content "$root\Cargo.toml") {
    if ($line -match '^\[(.+)\]\s*$') { $inPackage = ($Matches[1] -eq 'package'); continue }
    if ($inPackage -and $line -match '^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"\s*$') { return $Matches[1] }
  }
  throw "Cargo.toml: no [package] version of the form MAJOR.MINOR.PATCH"
}

# The commit the tag names on the remote: the peeled line for an annotated tag, the tag line itself for a light one.
function Get-RemoteTagCommit([string]$tag) {
  $lines = @(git ls-remote --tags $RemoteUrl "refs/tags/$tag")
  if ($LASTEXITCODE -ne 0) { throw "git ls-remote $RemoteUrl failed" }
  $plain = $null; $peeled = $null
  foreach ($l in $lines) {
    $f = $l -split "\s+"
    if ($f.Count -lt 2) { continue }
    if ($f[1] -eq "refs/tags/$tag") { $plain = $f[0] }
    if ($f[1] -eq "refs/tags/$tag^{}") { $peeled = $f[0] }
  }
  if (-not $plain) { return $null }
  if ($peeled) { return $peeled } else { return $plain }
}

function Find-Iscc {
  $candidates = @()
  if ($env:FINALTOOLS_ISCC) { $candidates += $env:FINALTOOLS_ISCC }
  foreach ($hive in 'HKCU', 'HKLM') {
    foreach ($name in 'Inno Setup 7_is1', 'Inno Setup 6_is1') {
      $key = "${hive}:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$name"
      $wow = "${hive}:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\$name"
      foreach ($k in $key, $wow) {
        if (Test-Path $k) {
          $loc = (Get-ItemProperty $k -ErrorAction SilentlyContinue).InstallLocation
          if ($loc) { $candidates += (Join-Path $loc 'ISCC.exe') }
        }
      }
    }
  }
  foreach ($base in "$env:LOCALAPPDATA\Programs", $env:ProgramFiles, ${env:ProgramFiles(x86)}) {
    if ($base) { $candidates += "$base\Inno Setup 7\ISCC.exe"; $candidates += "$base\Inno Setup 6\ISCC.exe" }
  }
  foreach ($c in $candidates) { if ($c -and (Test-Path $c)) { return (Resolve-Path $c).Path } }
  throw "Inno Setup's ISCC.exe was not found. Install Inno Setup 7 (winget install --id JRSoftware.InnoSetup.7 --exact) or set FINALTOOLS_ISCC to its ISCC.exe."
}

function Assert-VersionResource([string]$file, [string]$version) {
  # Inno Setup pads its version strings with spaces; the launcher's are exact.
  $info = (Get-Item $file).VersionInfo
  $fileVersion = "$($info.FileVersion)".Trim()
  $productVersion = "$($info.ProductVersion)".Trim()
  if ($productVersion -ne $version -or $fileVersion -ne $version) {
    throw "$file carries version '$fileVersion' / '$productVersion', expected '$version'"
  }
}

# 1. Clean tree, version.
if ($Publish -and $SkipTagCheck) { throw "-SkipTagCheck cannot be combined with -Publish" }
$dirty = git status --porcelain
if ($LASTEXITCODE -ne 0) { throw "git status failed" }
if ($dirty) { throw "the working tree is not clean:`n$($dirty -join "`n")" }
$version = Get-CargoVersion
$tag = "v$version"
$head = git rev-parse HEAD
Write-Host "FinalTools $version ($tag), HEAD $head"

# 2. The tag: local, on the remote, and the same commit.
if ($Publish) {
  if (-not $Notes) { throw "-Publish needs -Notes <release notes file>" }
  if (-not (Test-Path $Notes)) { throw "release notes file not found: $Notes" }
}
if ($SkipTagCheck) {
  Write-Host "tag check skipped (-SkipTagCheck): a dry run, nothing can be published from it"
} else {
  $pointing = @(git tag --points-at HEAD)
  if ($pointing -notcontains $tag) {
    throw "tag $tag does not point at HEAD. Create and push it first:`n  git tag -a $tag -m 'FinalTools $version'`n  git push origin $tag"
  }
  $remote = Get-RemoteTagCommit $tag
  if (-not $remote) { throw "tag $tag is not on $Repo yet. Push it first:`n  git push origin $tag" }
  if ($remote -ne $head) { throw "tag $tag on $Repo names commit $remote, but HEAD is $head" }
  Write-Host "tag $tag on $Repo names HEAD"
}

# 3. The release launcher: the executable cargo reports for this very build.
Write-Host "== cargo build --release --offline --locked"
$messages = @(& cargo build --release --offline --locked --message-format=json-render-diagnostics)
if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit code $LASTEXITCODE)" }
$exe = $null
foreach ($m in $messages) {
  if (-not ("$m".StartsWith('{'))) { continue }
  $j = "$m" | ConvertFrom-Json
  if ($j.reason -eq 'compiler-artifact' -and $j.target.name -eq 'finaltools' -and @($j.target.kind) -contains 'bin' -and $j.executable) {
    $exe = $j.executable
  }
}
if (-not $exe -or -not (Test-Path $exe)) { throw "cargo reported no finaltools executable for this build" }
Write-Host "launcher: $exe"

# 4. Tests that need no desktop.
if (-not $SkipTests) {
  Invoke-Checked "launcher binary tests" { cargo test --offline --locked -p finaltools --bin finaltools }
  Invoke-Checked "pure crate tests" { cargo test --offline --locked -p ft-common -p ft-launcher-core -p ft-clip-core -p ft-actions-core -p ft-prefs-core }
}

# 5. The version inside the launcher.
Assert-VersionResource $exe $version

# 6. The installer.
$iscc = Find-Iscc
Write-Host "ISCC: $iscc"
$out = Join-Path $root $OutDir
New-Item -ItemType Directory -Force $out | Out-Null
$b64 = (Get-Content -Raw "$root\assets\brand\app-icon.ico.b64") -replace '\s', ''
$ico = Join-Path $out "app-icon.ico"
[IO.File]::WriteAllBytes($ico, [Convert]::FromBase64String($b64))
$setupName = "FinalTools-$version-Setup.exe"
$setup = Join-Path $out $setupName
if (Test-Path $setup) { Remove-Item $setup -Force }
Invoke-Checked "ISCC installer\FinalTools.iss" {
  & $iscc "/DAppVersion=$version" "/DExePath=$exe" "/DSetupIcon=$ico" "/O$out" /Qp "$root\installer\FinalTools.iss"
}
if (-not (Test-Path $setup)) { throw "ISCC produced no $setup" }

# 7. Checksums; the installer's own version.
Assert-VersionResource $setup $version
$hash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
$sums = Join-Path $out "SHA256SUMS.txt"
[IO.File]::WriteAllText($sums, "$hash  $setupName`n", (New-Object System.Text.UTF8Encoding $false))
Write-Host ""
Write-Host "installer : $setup ($([math]::Round((Get-Item $setup).Length / 1MB, 2)) MB)"
Write-Host "sha256    : $hash"
Write-Host "checksums : $sums"

# 8. Publishing, only when asked.
$command = "gh release create $tag `"$setup`" `"$sums`" -R $Repo --verify-tag --title `"FinalTools $version`" --notes-file `"<notes>`""
if ($Publish) {
  Invoke-Checked "gh release create $tag" {
    gh release create $tag $setup $sums -R $Repo --verify-tag --title "FinalTools $version" --notes-file $Notes
  }
  Write-Host "published: https://github.com/$Repo/releases/tag/$tag"
} else {
  Write-Host ""
  if ($SkipTagCheck) {
    Write-Host "Not published (dry run). With $tag created, pushed and checked, the owner runs:"
  } else {
    Write-Host "Not published. The owner runs:"
  }
  Write-Host "  $command"
}
