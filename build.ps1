# Build: dist\DonathonTimer.exe (with icon) + dist\DonathonTimer-Setup.exe (installer).
# The build folder lives at a short path (Windows 260-char path limit).
$ErrorActionPreference = 'Continue'
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\Temp\donathon-target"
Set-Location $PSScriptRoot

# LLVM-MinGW has no libgcc/libgcc_eh for build scripts - make stand-ins (once)
$hl = "$PSScriptRoot\.cargo\hostlibs"
if (-not (Test-Path "$hl\libgcc.a")) {
    $clang = (Get-Command x86_64-w64-mingw32-clang -ErrorAction Stop).Source
    $root = Split-Path (Split-Path $clang)
    New-Item -ItemType Directory -Force $hl | Out-Null
    $rt = Get-ChildItem "$root\lib\clang\*\lib\windows\libclang_rt.builtins-x86_64.a" | Select-Object -First 1
    Copy-Item $rt.FullName "$hl\libgcc.a"
    Copy-Item "$root\x86_64-w64-mingw32\lib\libunwind.a" "$hl\libgcc_eh.a"
}

cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force "$PSScriptRoot\dist" | Out-Null
$exe = "$PSScriptRoot\dist\DonathonTimer.exe"
Copy-Item "$env:CARGO_TARGET_DIR\x86_64-pc-windows-gnullvm\release\DonathonTimer.exe" $exe -Force
python "$PSScriptRoot\set_icon.py" $exe "$PSScriptRoot\assets\icon.ico"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# installer
$version = (Select-String -Path "$PSScriptRoot\Cargo.toml" -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { Write-Host "Inno Setup 6 not found - installer skipped (winget install JRSoftware.InnoSetup)"; exit 1 }
& $iscc /Q "/DAppVersion=$version" "$PSScriptRoot\installer.iss"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Get-ChildItem "$PSScriptRoot\dist\*.exe" | Select-Object Name, @{n='MB';e={[math]::Round($_.Length/1MB,1)}}
"version $version"
