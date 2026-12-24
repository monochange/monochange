# Release cohorts

Three parts of one repository, each with its own release pull request. Merging one releases only that part.

| Cohort     | Packages                             | Release pull request                                                                                                      |
| ---------- | ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------- |
| `backend`  | group `backend`: `api`, `api-types`  | [Frozen cut](https://monochange.dev/book/guide/16-frozen-release-cuts), so that frequent merges do not restart its checks |
| `frontend` | `web`, tagged but not published      | Rolling                                                                                                                   |
| `sdk`      | group `sdk`: `sdk-js` and `sdk-rust` | Rolling, and takes GitHub's `Latest` badge                                                                                |

`sdk-rust` depends on `api-types`. When the backend releases a new `api-types`, monochange adds a changeset for `sdk-rust`, which the next SDK release includes.

## Try it

```bash
monochange step validate
monochange cohorts list
monochange preview --cohort all
```

The last command shows three independent releases:

```text
Cohort `backend` (1)
  backend  backend/v1.5.0  group

Cohort `frontend` (1)
  web  web/v3.1.1  package

Cohort `sdk` (1)
  sdk  v2.1.0  group

• All-cohort release preview · 3 cohorts · 3 releasing · 3 release targets · dry-run, no files were changed
```

## The workflow

[`.github/workflows/release.yml`](./.github/workflows/release.yml) opens one release pull request per cohort, publishes a cohort when its pull request is merged, and copies published backend releases to `main` in a sync pull request.

Before you copy it:

- Pin a `@monochange/cli` version that supports cohorts. Version 0.27.0 and earlier do not.
- Replace `owner` and `repo` in `monochange.toml`.
- Allow GitHub Actions to create pull requests in the repository's Actions settings.
- Create the labels `release`, `automated`, `release-sync`, `release:backend`, `release:frontend`, and `release:sdk`.
- Set up trusted publishing for the published packages: `acme-api-types`, `acme-sdk`, and `@acme/sdk` here.

The [release cohorts guide](https://monochange.dev/book/guide/18-release-cohorts) explains each part, including how to move an existing repository to cohorts.
