# Workflows

- `ci.yml`: runs formatter, linter and tests on Windows and Linux on every push, except on `main`, where the next one runs it.
- `installers.yml`: on every push to `main` it runs the checks, builds the installers and publishes them as
  release `build-<n>`, which installed copies offer as an update. The five newest releases are kept. Started
  by hand on another branch, it only builds.
