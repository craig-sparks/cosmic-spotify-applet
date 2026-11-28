# Releasing

Branching model: `main` (releases) ← `develop` (integration) ← `feature/*` / `bugfix/*`.
Feature and bugfix PRs are **squash-merged** into `develop`. Releases go from `develop`
to `main` through a release branch and are merged with a **normal merge commit**
(never squash, or `main` and `develop` drift apart).

**Every PR references an issue.** Feature and bugfix PRs say `Closes #N`, so the issue
closes on merge; if the work has no issue yet, open one first and use its number in
the branch name (`feature/N-slug`, `bugfix/N-slug`). Release PRs list the issues they
ship instead (`Includes #24, #29`). New PRs are pre-filled from
[`.github/pull_request_template.md`](.github/pull_request_template.md).

## Choosing the version

[Semantic versioning](https://semver.org/). While we're on 0.x:

| Since the last release…  | Bump  | Example       |
|--------------------------|-------|---------------|
| at least one new feature | minor | 0.1.0 → 0.2.0 |
| only bug fixes           | patch | 0.2.0 → 0.2.1 |

1.0.0 is for when the applet is considered stable.

## Steps

Replace `X.Y.Z` with the new version.

### 1. Release branch

```sh
git switch develop && git pull
git switch -c release/vX.Y.Z
```

### 2. Bump the version

- `Cargo.toml`: set `version = "X.Y.Z"`
- Run `cargo build` so `Cargo.lock` picks up the new version too (commit both)

### 3. Update the changelog

In `CHANGELOG.md`:

- Move everything under `## [Unreleased]` into a new `## [X.Y.Z] - YYYY-MM-DD` section
  and leave `## [Unreleased]` empty
- At the bottom, point `[Unreleased]` at `compare/vX.Y.Z...HEAD` and add
  `[X.Y.Z]: .../compare/v<previous>...vX.Y.Z`

### 4. Pull request into `main`

```sh
git commit -am "Prepare release vX.Y.Z"
git push -u origin release/vX.Y.Z
gh pr create --base main --title "Release vX.Y.Z"
```

In the description, list the issues the release ships (`Includes #24, #29`), the
same ones the changelog section links to.

Review, then merge with **"Create a merge commit"**.

### 5. Tag and publish

```sh
git fetch && git switch main && git pull
grep '^version' Cargo.toml        # must say X.Y.Z
git tag -a vX.Y.Z -m "vX.Y.Z"
git push origin vX.Y.Z
gh release create vX.Y.Z --title "vX.Y.Z" --notes "<the X.Y.Z section of CHANGELOG.md>"
```

### 6. Bring `develop` up to date and clean up

```sh
git switch develop && git merge --ff-only main && git push
git branch -d release/vX.Y.Z
git push origin --delete release/vX.Y.Z
```

(If `develop` gained commits during the release, use a normal `git merge main` instead
of `--ff-only`.)
