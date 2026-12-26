# AGENTS.md: Repo hygiene

Scope: branching, remotes and safety. The design is in [README.md](README.md).

## Branches

Single trunk: `main`. Use short-lived `feature/x` or `fix/x` branches, open a
pull request on GitHub, and delete the branch once merged.

## Remotes

- `origin`: GitHub (`Breadway/breadcode`). The primary: push and open PRs here.
- `forgejo`: `git.breadway.dev/Breadway/breadcode`. The secondary copy. Do not
  merge PRs there: work merged only on a mirror can be overwritten.

Issues are tracked on breadboard under the key `CODE`.

Every PR description needs a closing line with the GitHub issue number, such as
`Closes #3 (CODE-3)`. Breadboard uses it to show the PR and issue as one; a plain
mention or a comment with the URL does not link them.

## Safety

- Tests only touch files they made themselves, in a temporary folder. Never run
  a copy, move or delete against the user's own files.
- Test windows in a private headless session, not a live one.

## Don't

- Don't embed credentials in remote URLs.
