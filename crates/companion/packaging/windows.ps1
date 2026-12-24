# Builds Booty for Windows and packs it: packaging\windows.ps1 <folder for Booty-Setup.exe>. Runs on Windows with Inno Setup 6.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = Resolve-Path "$PSScriptRoot\..\..\.."
$place = (New-Item -ItemType Directory -Force $Out).FullName
$target = 'x86_64-pc-windows-msvc'
# Microsoft's C library goes inside, so that nothing has to be installed first.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $root
try {
    cargo build --locked --release --target $target -p booty-companion -p booty-cardmaker --bins

    $folder = (New-Item -ItemType Directory -Force (Join-Path $place 'Booty')).FullName
    $built = "target\$target\release"
    # The app looks for the helper next to itself, under this name.
    Copy-Item "$built\booty-companion.exe" "$folder\Booty.exe"
    Copy-Item "$built\booty-sd-writer.exe" $folder
    Copy-Item LICENSE "$folder\LICENSE.txt"
    Copy-Item crates\ui\assets\fonts\OFL.txt $folder
    foreach ($program in Get-ChildItem $folder -Filter *.exe) {
        $inside = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($program.FullName))
        if ($inside -match '(?i)vcruntime\d+\.dll|msvcp\d+\.dll|api-ms-win-crt') { throw "$program needs $($Matches[0])" }
    }
    $version = (cargo pkgid -p booty-companion) -replace '.*[#@]'
    & "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Qp "/DVersion=$version" "/DFiles=$folder" "/O$place" "$PSScriptRoot\windows.iss"
    Remove-Item -Recurse $folder
} finally {
    Pop-Location
}
