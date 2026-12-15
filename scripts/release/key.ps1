# Makes the key that signs Galamay's updates. Run it once, on your own computer:
#
#   pwsh scripts/release/key.ps1
#
# The private key stays in a folder outside the repository and goes to GitHub
# only as an encrypted Actions secret. The public key goes into
# tauri.release.json, which is committed. The app installs only updates
# signed with this key, so whoever loses it can no longer update the installed
# copies: keep a backup of the folder and the password.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '../..')
$folder = Join-Path $HOME '.galamay-release'
$key = Join-Path $folder 'updater.key'

if (Test-Path $key) {
    Write-Host "There is a key already: $key"
} else {
    New-Item -ItemType Directory -Force $folder | Out-Null
    Write-Host 'Choose a password for the key. You type it twice here, and once more for GitHub.'
    Push-Location (Join-Path $root 'apps/desktop')
    try { pnpm exec tauri signer generate -w $key } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $key)) { throw 'The key was not made.' }
}

$public = (Get-Content "$key.pub" -Raw).Trim()
$config = Join-Path $root 'apps/desktop/src-tauri/tauri.release.json'
$text = [IO.File]::ReadAllText($config)
[IO.File]::WriteAllText($config, [regex]::Replace($text, '("pubkey": ")[^"]*(")', "`${1}$public`${2}"))
Write-Host 'The public key is in tauri.release.json.'

Get-Content $key -Raw | gh secret set TAURI_SIGNING_PRIVATE_KEY --repo VoxDroid/Galamay
if ($LASTEXITCODE -ne 0) { throw 'GitHub did not take the key.' }
Write-Host 'Now the password of the key, for GitHub (it is not shown):'
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo VoxDroid/Galamay
if ($LASTEXITCODE -ne 0) { throw 'GitHub did not take the password.' }
Write-Host "Done. Back up $folder, then commit apps/desktop/src-tauri/tauri.release.json."
