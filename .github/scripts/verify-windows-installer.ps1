<#
.SYNOPSIS
Installs, launches and uninstalls a Tile NSIS setup .exe the way a user would,
asserting the Authenticode signatures when signing is required.

.DESCRIPTION
Shared by release.yml and windows-signing-check.yml, so the non-publishing
signing check asserts exactly what a release asserts before it publishes.

.PARAMETER ArtifactPaths
The JSON array tauri-action reports as `artifactPaths`.

.PARAMETER Version
The version the installer must register in Add/Remove Programs, without a
leading "v".

.PARAMETER RequireSignature
Fail unless the installer and the installed tile.exe carry valid Authenticode
signatures and the installer is timestamped.
#>
param(
  [Parameter(Mandatory)] [string] $ArtifactPaths,
  [Parameter(Mandatory)] [string] $Version,
  [switch] $RequireSignature
)

$ErrorActionPreference = 'Stop'

$setup = ($ArtifactPaths | ConvertFrom-Json) |
  Where-Object { $_ -like '*-setup.exe' } | Select-Object -First 1
if (-not $setup) {
  throw "No NSIS setup .exe found in build artifacts: $ArtifactPaths"
}
Write-Host "=== installer: $setup ==="

# Authenticode first: an unsigned installer must never reach the release once
# signing is supposed to be on.
$signature = Get-AuthenticodeSignature -FilePath $setup
Write-Host "Signature status: $($signature.Status)"
if ($RequireSignature) {
  if ($signature.Status -ne 'Valid') {
    throw "Installer signature is $($signature.Status), expected Valid: $($signature.StatusMessage)"
  }
  Write-Host "Signed by: $($signature.SignerCertificate.Subject)"
  if (-not $signature.TimeStamperCertificate) {
    throw "Installer is signed but not timestamped; the signature will expire with the certificate."
  }
  Write-Host "Timestamped by: $($signature.TimeStamperCertificate.Subject)"
}

# /S is the NSIS silent switch. A per-user install needs no elevation, which is
# precisely why it can be exercised on a CI runner at all.
Write-Host "=== silent install ==="
$install = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru
if ($install.ExitCode -ne 0) {
  throw "Installer exited with code $($install.ExitCode)"
}

# The Add/Remove Programs entry is the installer's contract with Windows: it is
# how users uninstall Tile and how package managers detect it. Read the install
# location from there rather than guessing a path, so a change to the NSIS
# layout surfaces here.
$arp = Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' |
  ForEach-Object { Get-ItemProperty $_.PSPath } |
  Where-Object { $_.DisplayName -eq 'Tile' } | Select-Object -First 1
if (-not $arp) {
  throw "No 'Tile' entry under HKCU Uninstall after installing; the installer did not register itself."
}

# NSIS writes InstallLocation with literal quotes around it, so the raw value is
# not a usable path — Join-Path would produce `"C:\...\Tile"\tile.exe`. Strip
# them and any trailing separator. The key is not guaranteed to exist at all,
# and calling .Trim() on a missing one yields "you cannot call a method on a
# null-valued expression", which says nothing about which registry value is
# absent.
if (-not $arp.InstallLocation) {
  throw "The 'Tile' Add/Remove Programs entry has no InstallLocation value; the installer did not record where it installed."
}
$installLocation = $arp.InstallLocation.Trim('"').TrimEnd('\')
if (-not (Test-Path -PathType Container $installLocation)) {
  throw "InstallLocation '$installLocation' does not exist as a directory."
}
Write-Host "Install location: $installLocation"
Write-Host "Display version:  $($arp.DisplayVersion)"
if ($arp.DisplayVersion -ne $Version) {
  throw "Installed version $($arp.DisplayVersion) does not match expected version $Version"
}

$exe = Join-Path $installLocation 'tile.exe'
if (-not (Test-Path $exe)) {
  throw "tile.exe not found at $exe"
}
$uninstaller = Join-Path $installLocation 'uninstall.exe'
if ($RequireSignature) {
  $exeSignature = Get-AuthenticodeSignature -FilePath $exe
  if ($exeSignature.Status -ne 'Valid') {
    throw "Installed tile.exe signature is $($exeSignature.Status), expected Valid. Only the installer was signed."
  }
  Write-Host "tile.exe signed by: $($exeSignature.SignerCertificate.Subject)"

  # Reported rather than enforced: users never launch the uninstaller from a
  # download, so an unsigned one does not change what SmartScreen shows them.
  if (Test-Path $uninstaller) {
    $uninstallerSignature = Get-AuthenticodeSignature -FilePath $uninstaller
    Write-Host "uninstall.exe signature: $($uninstallerSignature.Status)"
    if ($uninstallerSignature.Status -ne 'Valid') {
      Write-Host "::warning::The installed uninstall.exe is not signed ($($uninstallerSignature.Status))."
    }
  }
}

# Tile is tray-only and never exits on its own, so "still running after a grace
# period" is the success condition. A missing WebView2 runtime or a broken
# bundle shows up as an immediate exit.
Write-Host "=== launch smoke test ==="
$app = Start-Process -FilePath $exe -PassThru
Start-Sleep -Seconds 15
if ($app.HasExited) {
  throw "tile.exe exited with code $($app.ExitCode) within 15s of launching."
}
Write-Host "Still running after 15s (pid $($app.Id))."
Stop-Process -Id $app.Id -Force
Start-Sleep -Seconds 2

Write-Host "=== silent uninstall ==="
if (-not (Test-Path $uninstaller)) {
  throw "Uninstaller not found at $uninstaller"
}
$uninstall = Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -PassThru
if ($uninstall.ExitCode -ne 0) {
  throw "Uninstaller exited with code $($uninstall.ExitCode)"
}
Write-Host "Installer verified."
