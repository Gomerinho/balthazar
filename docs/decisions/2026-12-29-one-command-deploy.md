# One command puts a commit live, no releases

> 2026-12-29

`make deploy` checks, builds and switches on the machine that serves the app. No version numbers, changelog,
published images, GitHub workflow, or notice of a newer version. `git log` is the history.

**Why.** One person writes the code and runs the only install, on the same machine. A release made them wait about
ten minutes for GitHub to build images that this machine builds itself, faster, since it keeps its caches.

**How it stays safe.** Nothing is switched unless every check and every build passed. The database is saved while
the app is stopped, and comes back with the old images when a new container does not answer.

**Given up.** Installing without building: `docker compose up --build` compiles the app. The app itself is compiled
with less optimisation (`backend-rs/Cargo.toml`), its dependencies are not.
