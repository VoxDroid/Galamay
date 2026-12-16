# Makes releases appear as published by you instead of by github-actions.
# GitHub names the owner of the token that publishes, so the last step of a
# release needs one of yours. Make it at
# https://github.com/settings/personal-access-tokens/new with
#
#   Resource owner          the account that owns the repository
#   Repository access       only VoxDroid/Galamay
#   Repository permissions  Contents: Read and write, and nothing else
#
#   pwsh scripts/release/publisher.ps1
#
# The token is typed here, into GitHub's own tool, and kept nowhere else: as
# an encrypted secret of the environment "publish", which only a version tag
# can use. Without it, or once it has expired, a release still works and
# github-actions publishes it.
$ErrorActionPreference = 'Stop'
$repo = 'VoxDroid/Galamay'
'{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}' |
    gh api -X PUT "repos/$repo/environments/publish" --input - --silent
if ($LASTEXITCODE -ne 0) { throw 'GitHub did not make the environment "publish".' }
$rules = gh api "repos/$repo/environments/publish/deployment-branch-policies" --jq '.branch_policies[].name'
if ($LASTEXITCODE -ne 0) { throw 'The rules of the environment "publish" could not be read.' }
if ($rules -notcontains 'v*.*.*') {
    gh api -X POST "repos/$repo/environments/publish/deployment-branch-policies" -f 'name=v*.*.*' -f type=tag --silent
    if ($LASTEXITCODE -ne 0) { throw 'The rule that only version tags may use the environment was not set.' }
}
Write-Host 'The token (it starts with "github_pat_"):'
gh secret set RELEASE_TOKEN --env publish --repo $repo
if ($LASTEXITCODE -ne 0) { throw 'The token was not stored.' }
Write-Host 'Stored. The next release is published in your name.'
