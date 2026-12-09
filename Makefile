.DEFAULT_GOAL := help

PRE_COMMIT ?= pre-commit
PNPM ?= pnpm
PYTHON ?= python3
DEV_COMPOSE := docker compose --file dev/compose.yml

.PHONY: help install format lint lint-workflows test-scripts migrations-check compose-check release-check \
	openapi contracts contracts-check \
	rust-check rust-test test-pg deny docker-build \
	web-install web-check web-build \
	worker-install worker-check gateway-contract-test \
	site-install site-dev site-check site-build \
	dev-up dev-down dev-reset dev-status dev-psql \
	check

help: ## Show available targets
	@awk 'BEGIN {FS = ":.*## "; printf "Usage: make <target> [PRE_COMMIT=command]\n\nTargets:\n"} /^[a-zA-Z_-]+:.*## / {printf "  %-16s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

install: ## Install pre-commit hooks and fetch locked Rust and Node dependencies
	$(PRE_COMMIT) install --install-hooks
	cargo fetch --locked
	$(MAKE) web-install
	$(MAKE) worker-install
	$(MAKE) site-install

format: ## Apply pre-commit and Rust formatting fixes
	@printf 'Running formatters and checks. Review any fixes and rerun.\n'
	cargo fmt --all
	$(PRE_COMMIT) run --all-files

lint: ## Run repository checks, including Markdown links, anchors, and rustfmt
	$(PRE_COMMIT) run --all-files --show-diff-on-failure

lint-workflows: ## Validate GitHub Actions workflows with actionlint in Docker
	docker run --rm -v "$$PWD:/repo" -w /repo rhysd/actionlint:1.7.12

test-scripts: ## Run repository tooling and release script tests
	$(PYTHON) scripts/test_validate_pr_title.py
	$(PYTHON) scripts/test_check_migrations.py
	$(PYTHON) scripts/release/test_release_tooling.py

migrations-check: ## Validate Core migration filenames and versions
	$(PYTHON) scripts/check_migrations.py

compose-check: ## Validate self-host Docker Compose manifests
	POSTGRES_PASSWORD=check-only docker compose --file deploy/self-host/compose.yaml config --quiet
	POSTGRES_PASSWORD=check-only docker compose --file deploy/self-host/compose.split.yaml config --quiet

release-check: ## Verify development version sentinels and crate packaging
	$(PYTHON) scripts/release/prepare_release.py --check-dev
	cargo package --workspace --locked --allow-dirty --no-verify
	@members=$$(tar -tzf target/package/owlspace-server-0.0.0-dev.crate) || exit; \
	for migration in crates/owlspace-server/migrations/*.sql; do \
	  printf '%s\n' "$$members" | grep -Fx "owlspace-server-0.0.0-dev/migrations/$${migration##*/}" || exit; \
	done

docker-build: ## Build and smoke-test the local owlspace-server container image
	docker build --tag owlspace-server:local .
	scripts/docker/smoke-server-image.sh owlspace-server:local 0.0.0-dev

openapi: ## Export deterministic Browser, Machine, Internal, and Webhook OpenAPI 3.1 documents
	@mkdir -p target/openapi
	cargo run --quiet --locked --package owlspace-types --bin export-openapi -- browser target/openapi/browser.json
	cargo run --quiet --locked --package owlspace-types --bin export-openapi -- machine target/openapi/machine.json
	cargo run --quiet --locked --package owlspace-types --bin export-openapi -- internal target/openapi/internal.json
	cargo run --quiet --locked --package owlspace-types --bin export-openapi -- webhook target/openapi/webhook.json

contracts: openapi ## Regenerate TypeScript API contracts for web/ and deploy/cloudflare/worker/
	node crates/owlspace-server/web/scripts/generate-contracts.mjs --write
	node deploy/cloudflare/worker/scripts/generate-contracts.mjs --write

contracts-check: openapi ## Verify generated TypeScript API contracts have zero drift
	node crates/owlspace-server/web/scripts/generate-contracts.mjs --check
	node deploy/cloudflare/worker/scripts/generate-contracts.mjs --check

rust-check: ## Check Rust formatting and Clippy (-D warnings) across the workspace
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

rust-test: ## Run Rust workspace unit and integration tests (Docker PG optional)
	cargo test --workspace --locked

test-pg: ## Run Rust workspace tests with Docker PostgreSQL 17 required
	OWLSPACE_REQUIRE_DOCKER=1 cargo test --workspace --locked

deny: ## Run cargo-deny advisories, licenses, bans, and sources checks
	cargo deny check advisories licenses bans sources

web-install: ## Install locked dependencies for the embedded PWA (crates/owlspace-server/web)
	$(PNPM) --dir crates/owlspace-server/web install --frozen-lockfile

web-check: ## Run lint, format, and type checks for the embedded PWA
	$(PNPM) --dir crates/owlspace-server/web run check

web-build: ## Build the embedded PWA bundle
	$(PNPM) --dir crates/owlspace-server/web run build

worker-install: ## Install locked dependencies for the Cloudflare Worker adapter
	$(PNPM) --dir deploy/cloudflare/worker install --frozen-lockfile

worker-check: ## Run lint, format, and type checks for the Cloudflare Worker adapter
	$(PNPM) --dir deploy/cloudflare/worker run check

gateway-contract-test: ## Run the shared Gateway contract against Rust and local Wrangler
	cargo build --locked --package owlspace-server
	OWLSPACE_GATEWAY_BIN="$(abspath $(or $(CARGO_TARGET_DIR),target))/debug/owlspace-server" $(PNPM) --dir deploy/cloudflare/worker test

site-install: ## Install locked dependencies for the public site
	$(PNPM) --dir site install --frozen-lockfile

site-dev: ## Start the public site local development server
	$(PNPM) --dir site dev

site-check: ## Run type, lint, and format checks for the public site
	$(PNPM) --dir site check

site-build: ## Build the public site and validate the Cloudflare Worker bundle
	$(PNPM) --dir site build
	$(PNPM) --dir site check:worker

dev-up: ## Start local PostgreSQL 17 (override OWLSPACE_DEV_POSTGRES_PORT per worktree)
	$(DEV_COMPOSE) up --detach --wait

dev-down: ## Stop local PostgreSQL 17
	$(DEV_COMPOSE) down --remove-orphans

dev-reset: ## Recreate local PostgreSQL 17 and delete all local data
	$(DEV_COMPOSE) down --volumes --remove-orphans
	$(DEV_COMPOSE) up --detach --wait

dev-status: ## Show local PostgreSQL 17 status
	$(DEV_COMPOSE) ps

dev-psql: ## Open psql in local PostgreSQL 17
	$(DEV_COMPOSE) exec postgres psql --username "$${OWLSPACE_DEV_POSTGRES_USER:-owlspace}" --dbname "$${OWLSPACE_DEV_POSTGRES_DB:-owlspace}"

check: lint lint-workflows test-scripts migrations-check compose-check rust-check contracts-check web-check web-build worker-check site-check site-build ## Run all local checks (run make test-pg for Docker PG tests)
