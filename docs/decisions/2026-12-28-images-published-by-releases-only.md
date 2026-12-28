# One release workflow, no other CI

> 2026-12-28

A version tag publishes the images and the GitHub release. Nothing else runs on GitHub: no pull
request checks, no CodeQL, no dependency robot, no nightly images.

**Why.** One person works here. The checks take seconds on their machine (`make check`), and the same checks
on GitHub took two to three minutes per change, CodeQL up to 18, for the same answer. `make release` runs
them before it tags.

**Given up.** arm64 images, the Helm chart, and the automatic reminder of outdated dependencies: ask an agent to
update them now and then, the lock files say what is installed.
