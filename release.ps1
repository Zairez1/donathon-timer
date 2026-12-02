# Publish a new version to GitHub. Programs that are already installed will pick it up on their own.
#   1) raise version = "..." in Cargo.toml
#   2) .\release.ps1 -Notes "what changed"
param([string]$Notes = "")
$ErrorActionPreference = 'Continue'
Set-Location $PSScriptRoot
$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$tag = "v$version"
gh release view $tag 2>$null | Out-Null
if ($LASTEXITCODE -eq 0) { Write-Host "Release $tag already exists - raise version in Cargo.toml first"; exit 1 }

& "$PSScriptRoot\build.ps1"
if ($LASTEXITCODE -ne 0) { Write-Host "Build failed"; exit 1 }

git add -A
git commit -m "Release $tag" 2>$null | Out-Null
git tag $tag
git push origin HEAD --tags
if ($Notes -eq "") { $Notes = "Donathon Timer $version" }
# DonathonTimer.exe is what auto-update downloads; Setup is for new installs
gh release create $tag "dist\DonathonTimer-Setup.exe" "dist\DonathonTimer.exe" --title "Donathon Timer $version" --notes $Notes
