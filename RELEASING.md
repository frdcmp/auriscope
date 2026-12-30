# Releasing Auriscope

Everything downstream — the GitHub release archives, the AUR package and the
in-app "new version available" notice — keys off one thing: an annotated
`vX.Y.Z` tag on `main`. Do the steps in this order.

## 1. Bump the version

- `Cargo.toml` and `app/Cargo.toml`: `version = "X.Y.Z"`, the same in both. Then
  `cargo build` so `Cargo.lock` picks it up.
- `assets/io.github.frdcmp.Auriscope.metainfo.xml`: add a `<release>` at the
  top of `<releases>` with today's date and a short `<description>`. Software
  centres show this text, and AppStream linters expect the newest entry to
  match the version being tagged.
- `packaging/arch/auriscope/PKGBUILD`: `pkgver=X.Y.Z`, `pkgrel=1`.

Commit: `git commit -am "Release vX.Y.Z"`.

## 2. Build, try, publish

```bash
./release.sh            # build and try, publish nothing
./release.sh publish    # the same, then tag, push and make the GitHub release
```

Nothing is compiled on GitHub, which only hosts the files. `release.sh` does it on
this computer, from a clean copy of the last commit, in a container
(`packaging/release/Dockerfile`):

- **checks:** format, clippy for Linux and Windows, the tests, and the build
  without default features that distributions use;
- **Linux:** built on Ubuntu 22.04, so that it runs on glibc 2.35 and newer;
- **Windows:** cross-compiled with the MinGW of a recent Debian (an old one makes programs
  that stop at once), and refused if it needs a library that
  Windows does not have;
- **macOS:** built on the Mac mini (`ssh macmini`, or `AURISCOPE_MAC`) from the
  same copy, by `packaging/release/mac.sh`: `Auriscope.app`, signed by itself
  (not by an Apple developer), tried there and zipped;
- **tried:** both archives are unpacked and run, the Windows one with Wine: the
  version, making a project, opening it. The window itself is not tried.

`publish` tags only what was built and tried, and the release appears with all six
files at once. If it stops halfway, the same command goes on from there. It needs
Docker, Wine and `gh`, signed in. The logs and what it keeps between builds are in
`target/release-build`.

Edit the release notes on GitHub if the generated list needs a human summary.
Leave the release published, not a draft or pre-release: the in-app update
check reads `/releases/latest`, which skips both.

## 3. AUR

Needs an AUR account with an SSH key. In `packaging/arch/auriscope/`:

```bash
updpkgsums                                # fills sha256sums from the tag tarball
makepkg --printsrcinfo > .SRCINFO
makepkg -sf                               # build it once, for real
```

Commit `PKGBUILD` and `.SRCINFO` here, then push the same two files to
`ssh://aur@aur.archlinux.org/auriscope.git` (the AUR repo holds only those two
files at its root). `auriscope-git` needs no change per release.

## 4. Windows

The zip on the GitHub release is the Windows distribution. People who
downloaded it get the in-app notice on their next launch, at most one check a
day; pressing it downloads the zip, checks it and replaces the programs. The
names of the archives are what it looks for: keep them as `release.sh` makes them. A winget manifest, so `winget upgrade`
handles it too, is the planned next step — see the roadmap in the README.

## Checklist

```
[ ] Cargo.toml and app/Cargo.toml version, Cargo.lock rebuilt
[ ] metainfo <release> entry
[ ] PKGBUILD pkgver / pkgrel
[ ] commit
[ ] ./release.sh publish
[ ] AUR: updpkgsums, .SRCINFO, push
```

## A new version of the toolkit

Windows shaders are compiled by Microsoft's compiler, which MinGW does not have: they are
kept in `packaging/windows-shaders/VERSION`. A new `gpui` needs a new folder, made on
Windows by building once and taking the `.cso` files out of `OUT_DIR` of
`gpui_renderer_d3d11`; then change the path in `packaging/release/inside.sh`.

## Conventions

- Tags are `vX.Y.Z`, semver. The update check compares the numeric part
  against `CARGO_PKG_VERSION`, so a tag like `v0.2.0-rc1` is seen as older
  than `v0.2.0` and as newer than `v0.1.9`; publish pre-releases as GitHub
  pre-releases and `/releases/latest` will skip them entirely.
- Never re-point a published tag. If the release is wrong, fix forward with a
  patch version.
