# Builds a FinalTools release on this machine: the release launcher, the installer, and the checksum file. Publishes
# nothing unless -Publish is given; the owner runs that step (it needs the owner's `gh` login).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 [-SkipTests] [-OutDir <folder>]
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Publish -Notes <release notes file>
#
# Steps, each stopping the script on failure:
#   1. the working tree is clean; the version is read from Cargo.toml ([package] version);
#   2. with -Publish: the tag v<version> points at HEAD (gh release create --verify-tag needs it on GitHub too);
#   3. `cargo build --release --offline --locked` (no network, the lockfile as committed);
#   4. unless -SkipTests: the launcher binary's own tests (src\gate.rs tripwires) and the pure crates' tests, offline;
#   5. the launcher's version resource reads back as <version>;
#   6. Inno Setup (ISCC.exe: $env:FINALTOOLS_ISCC, then its uninstall entry's InstallLocation under HKCU and HKLM,
#      then the default user and machine folders) compiles installer\FinalTools.iss into
#      <OutDir>\FinalTools-<version>-Setup.exe, with the brand icon decoded from assets\brand\app-icon.ico.b64;
#   7. <OutDir>\SHA256SUMS.txt (sha256sum format), and the installer's version resource reads back as <version>;
#   8. with -Publish: `gh release create v<version> <installer> <checksums> --verify-tag --title --notes-file`.
# Without -Publish the script prints that command and ends. Nothing here writes the clipboard.
[CmdletBinding()]
param(
  [switch]$Publish,
  [string]$Notes,
  [switch]$SkipTests,
  [string]$OutDir = "target\installer"
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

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
$dirty = git status --porcelain
if ($LASTEXITCODE -ne 0) { throw "git status failed" }
if ($dirty) { throw "the working tree is not clean:`n$($dirty -join "`n")" }
$version = Get-CargoVersion
$tag = "v$version"
Write-Host "FinalTools $version ($tag), HEAD $(git rev-parse --short HEAD)"

# 2. The tag, when publishing.
if ($Publish) {
  if (-not $Notes) { throw "-Publish needs -Notes <release notes file>" }
  if (-not (Test-Path $Notes)) { throw "release notes file not found: $Notes" }
  $pointing = @(git tag --points-at HEAD)
  if ($pointing -notcontains $tag) {
    throw "tag $tag does not point at HEAD. Create and push it first:`n  git tag -a $tag -m 'FinalTools $version'`n  git push origin $tag"
  }
}

# 3. The release launcher.
Invoke-Checked "cargo build --release --offline --locked" { cargo build --release --offline --locked }
$exe = Join-Path $root "target\release\finaltools.exe"
if (-not (Test-Path $exe)) { throw "release build produced no $exe" }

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
$command = "gh release create $tag `"$setup`" `"$sums`" --verify-tag --title `"FinalTools $version`" --notes-file `"<notes>`""
if ($Publish) {
  Invoke-Checked "gh release create $tag" {
    gh release create $tag $setup $sums --verify-tag --title "FinalTools $version" --notes-file $Notes
  }
  Write-Host "published: https://github.com/finalseries/FinalTools/releases/tag/$tag"
} else {
  Write-Host ""
  Write-Host "Not published. After tagging and pushing $tag, the owner runs:"
  Write-Host "  $command"
}
