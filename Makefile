# One command per task. `make` alone lists them.

BUN  := $(shell command -v bun || echo npx --yes bun@1)
DATA := $(CURDIR)/backend-rs/.local

.PHONY: help dev dev-prod-like dev-backend dev-frontend dev-data verify verify-check verify-self verify-pr hooks \
        check check-backend check-frontend check-services \
        check-repo check-types check-layers check-rules types fix deps warm new-migration deploy
.DEFAULT_GOAL := help

help: ## this list
	@grep -hE '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | sed -E 's/:.*## /\t/' | expand -t 18

dev: ## the app: backend on :8080 with its own SQLite database, Vite on :5173, or the next free ports
	+@backend-rs/scripts/dev

dev-prod-like: ## production-like single binary serving built SPA, sidecar key, and proxy headers
	+@backend-rs/scripts/dev-prod-like

# Not `cargo run`: the save holds cargo's lock for a moment, and the app must not wait for it.
# The database is encrypted with a key kept in secrets/: move or delete both together.
dev-backend: warm
	@mkdir -p $(DATA)/secrets
	cd backend-rs && cargo build --target-dir target
	@backend-rs/scripts/target-cache save > /dev/null 2>&1 & \
	  cd backend-rs && PICSOU_PROFILE=dev \
	  DATABASE_URL="$${DATABASE_URL:-sqlite://$(DATA)/picsou.db}" \
	  PICSOU_SECRETS_DIR="$${PICSOU_SECRETS_DIR:-$(DATA)/secrets}" exec target/debug/picsou

SCENARIO ?= basic
dev-data: warm ## fill the empty database of `make dev` with invented data (SCENARIO=basic|edge)
	cd backend-rs && cargo build --target-dir target
	@backend-rs/scripts/dev-data --scenario "$(SCENARIO)"

dev-frontend: | frontend/node_modules
	cd frontend && $(BUN) run dev

PATHS ?= /
PHASE ?= after
verify: ## verify routes across viewports, themes, privacy, and failure probes (URL=, PATHS=, SCENARIO=, PHASE=, VIDEO=1, PROBES=, ARGS=)
	@scripts/verify-scenario --scenario "$(SCENARIO)" --phase "$(PHASE)" \
	  $(if $(URL),--url "$(URL)") \
	  $(foreach p,$(PATHS),--path "$(p)") \
	  $(if $(DEV_NOW),--dev-now "$(DEV_NOW)") \
	  $(if $(filter 1 true yes,$(VIDEO)),--video) \
	  $(foreach probe,$(PROBES),--expect-status "$(probe)") \
	  $(ARGS)

verify-check: ## fail if runtime changes lack fresh passing desktop+mobile `make verify` proof
	@scripts/verify-gate check

verify-self: ## exercise every branch of verify-scenario & verify-gate (basic+edge, --url, video, gate, PR check)
	@scripts/verify-gate self-check

verify-pr: ## validate a PR description against the proof template and reject local excuses (PR= or FILE=)
	@scripts/verify-gate pr $(if $(FILE),--file "$(FILE)",$(PR))

hooks: ## enable .githooks/pre-push so `git push` runs `make verify-check` automatically
	@git config core.hooksPath .githooks && echo "✓ git hooks enabled (.githooks/pre-push)"

check: warm ## everything there is to run before a commit
	@$(MAKE) --no-print-directory -j4 check-backend check-frontend check-services check-types check-repo
	@backend-rs/scripts/target-cache save

check-backend: check-layers check-rules ## layers, rules, rustfmt and clippy
	cd backend-rs && cargo fmt --all --check \
	  && cargo clippy --locked --workspace --exclude picsou-typegen -- -D warnings

check-frontend: | frontend/node_modules ## oxlint (with types), oxfmt, compiled theme
	cd frontend && $(BUN) run check

check-services: ## the Python sidecars (ruff, ty, our own rules) and the shell scripts (needs uv)
	@services/check.sh

# Reads the Rust sources: neither the backend nor its database has to be built. Run from
# backend-rs, for its cargo settings and so that it prints paths as clippy does.
TYPEGEN_CRATE := --quiet --locked --package picsou-typegen --profile typegen --target-dir target/typegen
TYPEGEN := cd backend-rs && cargo run $(TYPEGEN_CRATE) --
TYPES := src ../frontend/src/types/api.gen.ts

types: ## rewrite the TypeScript types from the Rust ones (after a change to what a route answers)
	$(TYPEGEN) $(TYPES)

check-repo: ## what no compiler sees: shipped migrations, dead links, personal data, sidecar ports and codes
	@./check-repo

check-types: ## the generated TypeScript types match the Rust ones, and clippy on what writes them
	$(TYPEGEN) $(TYPES) --check
	cd backend-rs && cargo clippy $(TYPEGEN_CRATE) -- -D warnings

check-layers: ## no backend module names one of a higher layer (backend-rs/layers.tsv)
	$(TYPEGEN) layers src layers.tsv

check-rules: ## the mistakes made here that clippy cannot see (backend-rs/typegen/src/rules.rs)
	$(TYPEGEN) rules src

fix: | frontend/node_modules ## format everything, apply the safe lint fixes
	cd backend-rs && cargo fmt --all
	services/check.sh fix
	cd frontend && $(BUN) run fix

deps frontend/node_modules: ## install the frontend packages (after a bun.lock change)
	cd frontend && $(BUN) install --frozen-lockfile

warm: ## clone this machine's last backend build into a new worktree
	@backend-rs/scripts/target-cache seed

MIGRATIONS := backend-rs/src/db/migrations
new-migration: ## NAME=x, the next SQLite migration, empty
	@echo "$(NAME)" | grep -Eqx '[a-z][a-z0-9_]*' || { echo "usage: make new-migration NAME=snake_case"; exit 1; }
	@last=$$(ls $(MIGRATIONS) | sed -nE 's/^V([0-9]+)__.*\.sql$$/\1/p' | sort -n | tail -1); \
	  file="$(MIGRATIONS)/V$$((last + 1))__$(NAME).sql"; \
	  echo "-- What changes, and why." > "$$file" && echo "$$file"

deploy: ## put the current commit live on this machine, rebuilding only what changed
	@docker/deploy
