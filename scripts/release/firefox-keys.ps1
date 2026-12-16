# Gives GitHub the two Mozilla keys that let a release sign the Firefox
# extension. Make them at https://addons.mozilla.org/developers/addon/api/key/
#
#   pwsh scripts/release/firefox-keys.ps1
#
# Both are typed here, into GitHub's own tool, and kept nowhere else. Without
# them a release still works; its Firefox file is then the unsigned one.
$ErrorActionPreference = 'Stop'
Write-Host 'The JWT issuer (it starts with "user:"):'
gh secret set AMO_JWT_ISSUER --repo VoxDroid/Galamay
Write-Host 'The JWT secret:'
gh secret set AMO_JWT_SECRET --repo VoxDroid/Galamay
