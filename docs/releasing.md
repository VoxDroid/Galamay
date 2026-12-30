# Releasing Galamay

A version tag makes a release. GitHub runs every check, builds the app for
Windows, Linux and macOS and both extensions, signs the installers for the
updater, and publishes the files on the Releases page. Installed copies of the app find
the new version there.

## Once, before the first release

1. **The key that signs updates.** In PowerShell 7, from the repository root
   (needs the GitHub CLI `gh`, signed in):

   ```
   pwsh scripts/release/key.ps1
   ```

   It asks for a password, makes the key in `.galamay-release` in your home
   folder, writes the public half into
   `apps/desktop/src-tauri/tauri.release.json`, and gives the private half
   and the password to GitHub as encrypted secrets of an environment named
   `release`, which only a version tag can use. Commit
   `tauri.release.json`. Back up the folder and the password: installed
   copies accept updates signed with this key only, so without it they have
   to be updated by hand.

2. **Optional: the Firefox extension.** Firefox installs signed extensions
   only. Make an API key at
   <https://addons.mozilla.org/developers/addon/api/key/>, then:

   ```
   pwsh scripts/release/firefox-keys.ps1
   ```

   It asks for the two values and gives them to GitHub. Without them a
   release has the unsigned Firefox file only, which Firefox loads just for
   testing (`about:debugging`).

3. **Optional: releases in your name.** GitHub shows who published a
   release, and that is `github-actions` unless the workflow has a token of
   yours. Make a fine-grained one at
   <https://github.com/settings/personal-access-tokens/new> for this
   repository only, with the permission Contents: Read and write and no
   other, then:

   ```
   pwsh scripts/release/publisher.ps1
   ```

   It asks for the token and gives it to GitHub as a secret that only a
   version tag can use. The token expires on the day you chose; after that,
   releases still work and show `github-actions` again until you run this
   with a new one.

## Each release

1. Say what is new in `CHANGELOG.md`, under Unreleased. The release page and
   the app show this text.
2. Run the long suites, which GitHub does not run: `pnpm e2e` in
   `apps/extension`, `apps/desktop` and `tests/e2e`.
3. From `main`, with everything committed:

   ```
   pwsh scripts/release/release.ps1 0.2.0
   ```

   It sets the version in every file, commits, tags, asks once, and pushes.

GitHub takes about an hour. The files appear together: the release stays a
draft until all of them are there.

| File | What it is |
| --- | --- |
| `Galamay-<version>-windows-setup.exe` | The setup program, for one user, without administrator rights |
| `Galamay-<version>-windows.msi` | The MSI, for every user of the computer, with administrator rights |
| `Galamay-<version>-windows-portable.zip` | The program in a folder of its own, which keeps its data there |
| `Galamay-<version>-linux.deb`, `.rpm`, `.AppImage` | The packages for Linux, 64-bit Intel and AMD |
| `Galamay-<version>-macos.dmg` | The disk image for macOS, for both processors |
| `Galamay-<version>-macos.app.tar.gz` | What an installed copy on macOS updates itself from |
| `galamay-extension-<version>-chrome-edge.zip` | The extension for Chrome and Edge, to load unpacked |
| `galamay-extension-<version>-firefox.xpi` | The extension for Firefox, signed by Mozilla (with the keys above) |
| `galamay-extension-<version>-firefox-unsigned.zip` | The same, unsigned |
| `latest.json` | What installed copies read to learn of the version |
| `LICENSES.txt` | The licence texts of the libraries and fonts inside |
| `SHA256SUMS.txt` | Checksums of all files |

Anyone can check that a file was built by this repository's workflow:
`gh attestation verify <file> --repo VoxDroid/Galamay`.

## How an update is trusted

The app asks `releases/latest/download/latest.json` for the newest version
and installs nothing by itself: the user starts an update. The downloaded
installer must carry a signature made with the key above, and the signature
must name the version that was offered, so an old installer cannot be passed
off as a new one. A copy made by the setup program is updated by the setup
program, one made by the MSI by the MSI (Windows asks for administrator
rights). On Linux a deb is updated by a deb, an rpm by an rpm (the system asks
for the administrator's password) and an AppImage replaces itself; on macOS
the app in Applications is replaced. A portable copy only says that there is a new version; its zip has
no update signature, only its checksum and the proof of where it was built.

In the workflow, one job builds and has no key. A second one, on a fresh
machine that builds nothing, signs the installers and checks the signatures
against the public key in `tauri.release.json`, as the app will: when they
do not fit, nothing is published. A third one publishes only files whose
checksums the second one wrote.

Anyone who can push a tag to the repository can start a release, so give
push rights with care. For one more step of safety, add yourself as a
required reviewer of the environment `release` (repository settings,
Environments): each release then waits for your click.

The app and its installers are not signed with a Windows code-signing certificate (one
costs money every year), so Windows SmartScreen warns on the first install.

## When something goes wrong

- A check failed: nothing was published. Fix it, then release the next
  version. Or, if nobody can have used the tag, take it back
  (`git push origin :v0.2.0`, `git tag -d v0.2.0`) and release again.
- Mozilla did not sign the Firefox extension (it was busy, or it blocked the
  address of GitHub's machine, which many projects share): the release is
  published without the signed file. Add it later with
  `gh workflow run sign-firefox.yml -f tag=v0.2.0`. It signs the unsigned file
  of that release, after checking it against the checksums, and adds the
  signed one.
- A bad version is out: release a fixed one. The app never goes back to an
  older version. Until the new one is ready, marking the older release as
  the latest on GitHub stops more copies from updating.

## Building the installers on your own computer

```
node scripts/license-texts.ts target/release-files/LICENSES.txt
cd apps/desktop
pnpm exec tauri build --config src-tauri/tauri.release.json
```

The release configuration builds the production extension before it packages,
so the app carries the one of the same commit.

The installers are then in `target/release/bundle`. They are not signed for
the updater; `node scripts/release/collect.ts <folder>` (after building both
extensions; it also makes the portable zip), `pnpm exec tauri signer sign
--app-version <version> <installer>` for each and
`node scripts/release/feed.ts <folder>` do what the workflow does next. A
plain `pnpm build` makes the program without an installer and without the
updater.

## Linux and macOS

`.github/workflows/packages.yml` builds their packages, installs the deb and
opens the disk image, and starts each once. It also runs for a pull request
that changes how they are made. They are built on the oldest Ubuntu that has
WebKitGTK 4.1, so that they run on older systems too.

The macOS app is signed for this computer only (ad hoc), not with an Apple
certificate, which has a yearly fee. Macs therefore ask before the first
start.
