# One command per task. `make` alone lists them.

COMPOSE := docker compose -f docker/docker-compose.yml
BUN     := $(shell command -v bun || echo npx --yes bun@1)
DATA    := $(CURDIR)/backend-rs/.local

.PHONY: help dev dev-backend dev-frontend check check-backend check-frontend check-services \
        check-types types fix deps warm new-migration build release
.DEFAULT_GOAL := help

help: ## this list
	@grep -hE '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | sed -E 's/:.*## /\t/' | expand -t 18

dev: ## the app: backend on :8080 with its own SQLite database, Vite on :5173
	@$(MAKE) --no-print-directory -j2 dev-backend dev-frontend

# The database is encrypted with a key kept in secrets/: move or delete both together.
dev-backend: warm
	@mkdir -p $(DATA)/secrets
	cd backend-rs && SPRING_PROFILES_ACTIVE=dev \
	  DATABASE_URL="$${DATABASE_URL:-sqlite://$(DATA)/picsou.db}" \
	  PICSOU_SECRETS_DIR="$${PICSOU_SECRETS_DIR:-$(DATA)/secrets}" exec cargo run

dev-frontend: | frontend/node_modules
	cd frontend && $(BUN) run dev

check: warm ## everything there is to run before a commit
	@$(MAKE) --no-print-directory -j4 check-backend check-frontend check-services check-types
	@backend-rs/scripts/target-cache save

check-backend: ## rustfmt and clippy
	cd backend-rs && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings

check-frontend: | frontend/node_modules ## oxlint (with types), oxfmt, compiled theme
	cd frontend && $(BUN) run check

check-services: ## the Python sidecars parse
	python3 -m compileall -q services

# Reads the Rust sources: neither the backend nor its database has to be built.
TYPEGEN := cd backend-rs/typegen && cargo run --quiet --locked --target-dir ../target/typegen -- \
           ../src ../../frontend/src/types/api.gen.ts

types: ## rewrite the TypeScript types from the Rust ones (after a change to what a route answers)
	$(TYPEGEN)

check-types: ## the generated TypeScript types match the Rust ones
	$(TYPEGEN) --check
	cd backend-rs/typegen && cargo fmt --check

fix: | frontend/node_modules ## format everything, apply the safe lint fixes
	cd backend-rs && cargo fmt
	cd frontend && $(BUN) run fix

deps frontend/node_modules: ## install the frontend packages (after a bun.lock change)
	cd frontend && $(BUN) install --frozen-lockfile

warm: ## clone this machine's last backend build into a new worktree
	@backend-rs/scripts/target-cache seed

MIGRATIONS := backend-rs/src/db/sqlite/migrations
new-migration: ## NAME=x, the next SQLite migration, empty
	@echo "$(NAME)" | grep -Eqx '[a-z][a-z0-9_]*' || { echo "usage: make new-migration NAME=snake_case"; exit 1; }
	@last=$$(ls $(MIGRATIONS) | sed -nE 's/^V([0-9]+)__.*\.sql$$/\1/p' | sort -n | tail -1); \
	  file="$(MIGRATIONS)/V$$((last + 1))__$(NAME).sql"; \
	  echo "-- What changes, and why." > "$$file" && echo "$$file"

build: ## the images, or only SERVICES="app tr-auth"
	$(COMPOSE) $(if $(SERVICES),,--profile all-connectors) build $(SERVICES)

# Dates the [Unreleased] notes, commits, tags and pushes. The tag publishes the images.
release: check ## VERSION=x.y.z, from an up-to-date main
	@echo "$(VERSION)" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' || { echo "usage: make release VERSION=x.y.z"; exit 1; }
	@test "$$(git branch --show-current)" = main && test -z "$$(git status --porcelain)" \
	  || { echo "release from a clean main"; exit 1; }
	git pull --ff-only origin main
	@test -z "$$(git tag --list $(VERSION))" || { echo "$(VERSION) is already tagged"; exit 1; }
	sed -i "s/^## \[Unreleased\]$$/&\n\n## [$(VERSION)] — $$(date +%F)/" CHANGELOG.md
	sed -i '0,/^version = .*/s//version = "$(VERSION)"/' backend-rs/Cargo.toml
	sed -i '0,/"version": .*/s//"version": "$(VERSION)",/' frontend/package.json
	cd backend-rs && cargo update --workspace --offline
	git commit -am "chore(release): $(VERSION)"
	git tag $(VERSION)
	git push --atomic origin main refs/tags/$(VERSION)
