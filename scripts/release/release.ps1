# Releases a version: sets it everywhere, commits, tags, and, after one
# question, pushes. GitHub then checks, builds and publishes it
# (.github/workflows/release.yml).
#
#   pwsh scripts/release/release.ps1 0.1.0
param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version)
$ErrorActionPreference = 'Stop'
Set-Location (Resolve-Path (Join-Path $PSScriptRoot '../..'))
function Invoke-Git { git @args; if ($LASTEXITCODE -ne 0) { throw "git $args did not work." } }

if ((git branch --show-current) -ne 'main') { throw 'Releases are made from main.' }
if (git status --porcelain --untracked-files=no) { throw 'There are changes that are not committed.' }
if (git tag --list "v$Version") { throw "The tag v$Version exists." }
Invoke-Git fetch --quiet origin main
if (git rev-list HEAD..origin/main) { throw 'GitHub has commits on main that are not here: pull first.' }
$config = Get-Content apps/desktop/src-tauri/tauri.release.json -Raw | ConvertFrom-Json
if (-not $config.plugins.updater.pubkey) { throw 'No update key yet: run pwsh scripts/release/key.ps1 once, and commit tauri.release.json.' }

node scripts/release/version.ts $Version
if ($LASTEXITCODE -ne 0) { throw 'The version was not set.' }
if (git status --porcelain --untracked-files=no) {
    Invoke-Git add -u
    Invoke-Git commit -m "Release $Version"
}
Invoke-Git tag -a "v$Version" -m "Galamay $Version"

Write-Host ''
Write-Host "Ready: commit $(git rev-parse --short HEAD), tag v$Version. Nothing has left this computer."
if ((Read-Host 'Push it, so GitHub publishes the release? Type yes') -ne 'yes') {
    Write-Host "Not pushed. Later: git push origin main v$Version. To take the tag back: git tag -d v$Version"
    return
}
Invoke-Git push --atomic origin main "v$Version"
Write-Host 'Pushed. Follow it at https://github.com/VoxDroid/Galamay/actions'
