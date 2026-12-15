# Makes the key that signs Galamay's updates. Run it once, on your own computer:
#
#   pwsh scripts/release/key.ps1
#
# The private key stays in a folder outside the repository and goes to GitHub
# only as an encrypted secret of the environment "release", which only a
# version tag can use. The public key goes into tauri.release.json, which is
# committed. The app installs only updates signed with this key, so whoever
# loses it can no longer update the installed copies: keep a backup of the
# folder and the password.
$ErrorActionPreference = 'Stop'
$repo = 'VoxDroid/Galamay'
$root = Resolve-Path (Join-Path $PSScriptRoot '../..')
$folder = Join-Path $HOME '.galamay-release'
$key = Join-Path $folder 'updater.key'

gh auth status --hostname github.com *> $null
if ($LASTEXITCODE -ne 0) { throw 'Sign in to the GitHub CLI first: gh auth login' }

function Read-Secret([string]$Question) {
    [Net.NetworkCredential]::new('', (Read-Host $Question -AsSecureString)).Password
}

if (Test-Path $key) {
    Write-Host "There is a key already: $key"
    $password = Read-Secret 'Its password'
} else {
    $password = Read-Secret 'Choose a password for the new key (12 characters or more)'
    if ($password.Length -lt 12) { throw 'Too short: the password protects every installed copy.' }
    if ($password -cne (Read-Secret 'Once more')) { throw 'The two are not the same.' }
    New-Item -ItemType Directory -Force $folder | Out-Null
    Push-Location (Join-Path $root 'apps/desktop')
    try { pnpm exec tauri signer generate --ci -p $password -w $key | Out-Null } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $key)) { throw 'The key was not made.' }
}

# A wrong password would only show in the release itself, so sign something now.
$try = New-TemporaryFile
Push-Location (Join-Path $root 'apps/desktop')
try {
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $password
    pnpm exec tauri signer sign -f $key --app-version 0.0.0 $try *> $null
    if ($LASTEXITCODE -ne 0) { throw 'The key does not open with this password.' }
} finally {
    Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
    Pop-Location
    Remove-Item $try, "$try.sig" -ErrorAction SilentlyContinue
}

$public = (Get-Content "$key.pub" -Raw).Trim()
$config = Join-Path $root 'apps/desktop/src-tauri/tauri.release.json'
$text = [IO.File]::ReadAllText($config)
[IO.File]::WriteAllText($config, [regex]::Replace($text, '("pubkey": ")[^"]*(")', "`${1}$public`${2}"))
Write-Host 'The public key is in tauri.release.json.'

# The environment, and the rule that only version tags may use it.
'{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}' |
    gh api -X PUT "repos/$repo/environments/release" --input - --silent
if ($LASTEXITCODE -ne 0) { throw 'GitHub did not make the environment "release".' }
$rules = gh api "repos/$repo/environments/release/deployment-branch-policies" --jq '.branch_policies[].name'
if ($rules -notcontains 'v*.*.*') {
    gh api -X POST "repos/$repo/environments/release/deployment-branch-policies" -f 'name=v*.*.*' -f type=tag --silent
    if ($LASTEXITCODE -ne 0) { throw 'GitHub did not take the rule for version tags.' }
}
(Get-Content $key -Raw).Trim() | gh secret set TAURI_SIGNING_PRIVATE_KEY --env release --repo $repo
if ($LASTEXITCODE -ne 0) { throw 'GitHub did not take the key.' }
$password | gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --env release --repo $repo
if ($LASTEXITCODE -ne 0) { throw 'GitHub did not take the password.' }
Write-Host "Done. Back up $folder, then commit apps/desktop/src-tauri/tauri.release.json."
