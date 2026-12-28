# ADR: Only a release publishes images

> Date: 2026-12-28
> Status: ✅ Active. Supersedes [Two release channels](./2026-12-23-stable-and-nightly-channels.md)

## Context

The project left the original repository, whose registry the Compose file and the chart still named:
an install would have run the other project's version. Each merge on `main` also rebuilt about twenty
images for two architectures, which nobody installed.

## Decision

1. Compose, the chart, the documentation and the update notice name `ghcr.io/gomerinho/balthazar` and
   this repository's releases.
2. Only a version tag publishes, once CI is green on it. A merge on `main` runs the checks alone.
3. The `nightly` channel is gone: it named images that merges on `main` pushed.

## Alternatives considered

- **Keep publishing on `main`**: a commit could be tried from the registry, at the cost of a full build
  each time. Building one image locally does the same.

## Consequences

- `latest` does not exist until the first release of this repository: until then, install with
  `docker compose up --build`.
- The update notice stays silent until that release is published on GitHub.
- The layer cache is written by releases, so an image build starts from the previous release.
