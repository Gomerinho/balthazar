# One command per task. CI calls the same targets (.github/workflows/ci.yml);
# CONTRIBUTING.md documents them.

COMPOSE  := docker compose -f docker/docker-compose.yml
REMOTE   ?= origin
PYTHON   ?= $(if $(shell command -v python3 2>/dev/null),python3,python)

.PHONY: check warm help docs-index changelog prepare-release dev dev-backend dev-frontend format deps \
        lint-backend lint-frontend build release new-migration new-connector

help:
	@echo "make dev                       backend on :8080 with SQLite, Vite on :5173"
	@echo "make format                    Prettier on the frontend sources"
	@echo "make new-connector NAME=x      generate an offline savings connector starter in connector-starters/"
	@echo "make new-migration NAME=x      scaffold the next migration (REMOTE=origin, or REMOTE=upstream from a fork; DRY_RUN=1, NO_FETCH=1)"
	@echo "make check                     fmt, clippy, ESLint, TypeScript: everything there is to run before a commit"
	@echo "make warm                      clone this machine's last backend build into a new worktree (seconds)"
	@echo "make lint-backend              cargo fmt --check and clippy"
	@echo "make lint-frontend             ESLint (zero warnings) and TypeScript"
	@echo "make docs-index                rewrite the tables of docs/INDEX.md from the notes (each release does it)"
	@echo "make build [SERVICES=...]      the app and sidecar images, through Compose"
	@echo "make changelog VERSION=x.y.z   move changelog.d/ and [Unreleased] into a [x.y.z] section"
	@echo "make prepare-release [VERSION=x.y.z]  the release commit: changelog, versions, What's New to fill in"
	@echo "make release VERSION=x.y.z     check CHANGELOG.md, tag, push the tag (CI publishes)"

# --- dev ---------------------------------------------------------------------

# The dev database and secrets live in backend-rs/.local/ (gitignored): the data is encrypted
# with CRYPTO_ENCRYPTION_KEY, so keep both together. Values already in the environment win.
DEV_DATA := backend-rs/.local

dev:
	$(MAKE) -j2 dev-backend dev-frontend

dev-backend:
	@mkdir -p $(DEV_DATA)/secrets
	cd backend-rs && SPRING_PROFILES_ACTIVE=dev \
	  DATABASE_URL="$${DATABASE_URL:-sqlite://$(CURDIR)/$(DEV_DATA)/picsou.db}" \
	  PICSOU_SECRETS_DIR="$${PICSOU_SECRETS_DIR:-$(CURDIR)/$(DEV_DATA)/secrets}" exec cargo run

dev-frontend: | frontend/node_modules
	cd frontend && bun run dev

format: | frontend/node_modules
	cd frontend && bun run format

# `deps` reinstalls after a lockfile change; other targets only install when missing.
deps frontend/node_modules:
	cd frontend && bun install --frozen-lockfile

# Make exports command-line variables. Read NAME in Python so it never becomes shell code.
new-connector:
	$(PYTHON) docs/templates/connector/new.py

# --- migrations --------------------------------------------------------------

# Scaffolds the next free migration (counting
# $(REMOTE)/main, every open $(REMOTE)/release/* branch, and the working tree) and registers the
# SQLite migration in backend-rs/src/db/sqlite/migrate.rs. Pass DRY_RUN=1 to preview or NO_FETCH=1
# to skip git fetch.
new-migration:
	@test -n "$(NAME)" || { echo "usage: make new-migration NAME=<snake_case> [REMOTE=origin|upstream] [DRY_RUN=1] [NO_FETCH=1]"; exit 1; }
	$(PYTHON) backend-rs/scripts/migrations.py new --remote "$(REMOTE)" $(if $(filter 1 true yes,$(DRY_RUN)),--dry-run) $(if $(filter 1 true yes,$(NO_FETCH)),--no-fetch) -- "$(NAME)"

# --- checks ------------------------------------------------------------------

# `save` keeps the build for the next worktree.
check: warm
	$(MAKE) --no-print-directory -j2 lint-backend lint-frontend
	@backend-rs/scripts/target-cache save

warm:
	@backend-rs/scripts/target-cache seed

lint-backend:
	cd backend-rs && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings

# theme:check fails when the compiled Astryx theme (src/astryx/picsou.*) is older than its source.
lint-frontend: | frontend/node_modules
	cd frontend && bun run lint --max-warnings=0 && bun run typecheck && bun run theme:check

# --- build and release -------------------------------------------------------

# Every image Compose builds (app, sidecars and their bases), or only SERVICES, resolved
# without a profile as a user's install does (the bases are build-only services).
build:
	$(COMPOSE) $(if $(SERVICES),,--profile all-connectors) build $(SERVICES)

# Pushing a version tag runs CI, which publishes the images and the chart once green.
# REMOTE is the repository that publishes (REMOTE=upstream from a fork).
# Only a commit already on $(REMOTE)/main is tagged, so the tag never publishes
# unreviewed work. A rerun after a failed push reuses the local tag if it is on HEAD.
# Same rule as the chart step in docker.yml: no leading zero in a numeric identifier.
SEMVER_N := (0|[1-9][0-9]*)
SEMVER_PRE := ($(SEMVER_N)|[0-9A-Za-z-]*[A-Za-z-][0-9A-Za-z-]*)
docs-index:
	$(PYTHON) .github/scripts/docs_index.py

changelog:
	@test -n "$(VERSION)" || { echo "usage: make changelog VERSION=x.y.z"; exit 1; }
	python3 .github/scripts/changelog.py release $(VERSION) $$(date +%F)

prepare-release:
	$(PYTHON) .github/scripts/prepare_release.py $(VERSION)

release:
	@echo "$(VERSION)" | grep -Eq "^$(SEMVER_N)\.$(SEMVER_N)\.$(SEMVER_N)(-$(SEMVER_PRE)(\.$(SEMVER_PRE))*)?$$" \
	  || { echo "usage: make release VERSION=x.y.z (no leading v)"; exit 1; }
	@grep -q '^## \[$(VERSION)\]' CHANGELOG.md \
	  || { echo "CHANGELOG.md has no '## [$(VERSION)]' section"; exit 1; }
	@test -z "$$(git status --porcelain)" || { echo "the working tree has uncommitted changes"; exit 1; }
	git fetch $(REMOTE) main
	@git merge-base --is-ancestor HEAD FETCH_HEAD || { echo "HEAD is not on $(REMOTE)/main"; exit 1; }
	@test -z "$$(git ls-remote --tags $(REMOTE) refs/tags/$(VERSION))" || { echo "$(REMOTE) already has tag $(VERSION)"; exit 1; }
	@if git rev-parse -q --verify refs/tags/$(VERSION) >/dev/null; then \
	  test "$$(git rev-parse refs/tags/$(VERSION)^{commit})" = "$$(git rev-parse HEAD)" \
	    || { echo "local tag $(VERSION) is not on HEAD (git tag -d $(VERSION) removes it)"; exit 1; }; \
	else git tag $(VERSION); fi
	git push $(REMOTE) refs/tags/$(VERSION)
