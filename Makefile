.DEFAULT_GOAL := help

PRE_COMMIT ?= pre-commit
PNPM ?= pnpm
PYTHON ?= python3
DEV_COMPOSE := docker compose --file dev/compose.yml

.PHONY: help install format lint lint-workflows test-scripts migrations-check compose-check release-check \
	openapi contracts contracts-check \
	rust-check rust-test test-pg deny docker-build mcp-interop-install \
	web-install web-check web-build web-test-e2e \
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
	$(MAKE) mcp-interop-install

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

release-check: web-build ## Verify development version sentinels and crate packaging
	$(PYTHON) scripts/release/prepare_release.py --check-dev
	cargo package --workspace --locked --allow-dirty --no-verify
	@members=$$(tar -tzf target/package/owlspace-server-0.0.0-dev.crate) || exit; \
	for migration in crates/owlspace-server/migrations/*.sql; do \
	  printf '%s\n' "$$members" | grep -Fx "owlspace-server-0.0.0-dev/migrations/$${migration##*/}" || exit; \
	done; \
	printf '%s\n' "$$members" | grep -Fx "owlspace-server-0.0.0-dev/web/dist/SHA256SUMS"
	sh scripts/release/check-server-package.sh

docker-build: ## Build and smoke-test the local owlspace-server container image
	docker build --tag owlspace-server:local .
	scripts/docker/smoke-server-image.sh owlspace-server:local 0.0.0-dev

openapi: ## Export deterministic Browser, Machine, Internal, and Webhook OpenAPI 3.1 documents
	@mkdir -p target/openapi
	@# Use Cargo's reported executable path so custom target directories work.
	@artifacts=$$(cargo build --quiet --locked --package owlspace-types --bin export-openapi --message-format=json-render-diagnostics) && \
	exporter=$$(printf '%s\n' "$$artifacts" | $(PYTHON) -c 'import json, sys; print(next(artifact["executable"] for line in sys.stdin if (artifact := json.loads(line)).get("executable")))') && \
	"$$exporter" browser target/openapi/browser.json && \
	"$$exporter" machine target/openapi/machine.json && \
	"$$exporter" internal target/openapi/internal.json && \
	"$$exporter" webhook target/openapi/webhook.json

contracts: openapi ## Regenerate TypeScript API contracts for web/ and deploy/cloudflare/worker/
	node crates/owlspace-server/web/scripts/generate-contracts.mjs --write
	node deploy/cloudflare/worker/scripts/generate-contracts.mjs --write

contracts-check: openapi ## Verify generated TypeScript API contracts have zero drift
	node crates/owlspace-server/web/scripts/generate-contracts.mjs --check
	node deploy/cloudflare/worker/scripts/generate-contracts.mjs --check

rust-check: web-build ## Check Rust formatting and Clippy (-D warnings) across the workspace
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

rust-test: web-build ## Run Rust workspace unit and integration tests (Docker PG optional)
	cargo test --workspace --locked

test-pg: web-build ## Run Rust workspace tests with a required shared PostgreSQL 17 instance
	# Cargo builds the CLI for its integration tests before running the workspace tests.
	OWLSPACE_CLI_BIN="$(abspath $(or $(CARGO_TARGET_DIR),target))/debug/owlspace" sh scripts/test-postgres.sh cargo test --workspace --locked

deny: ## Run cargo-deny advisories, licenses, bans, and sources checks
	cargo deny check advisories licenses bans sources

mcp-interop-install: ## Install locked dependencies for the MCP client interop tests
	cd crates/owlspace-server/tests/interop/mcp && $(PNPM) install --frozen-lockfile

web-install: ## Install locked dependencies for the embedded PWA (crates/owlspace-server/web)
	cd crates/owlspace-server/web && $(PNPM) install --frozen-lockfile

web-check: ## Run lint, format, and type checks for the embedded PWA
	cd crates/owlspace-server/web && $(PNPM) run check

web-build: ## Build the embedded PWA bundle
	cd crates/owlspace-server/web && $(PNPM) run build

web-test-e2e: web-build ## Run real Chromium tests against the embedded app and PostgreSQL 17
	cargo build --locked --package owlspace-server --bin owlspace-server
	cd crates/owlspace-server/web && OWLSPACE_SERVER_BIN="$(abspath $(or $(CARGO_TARGET_DIR),target))/debug/owlspace-server" $(PNPM) run test:e2e

worker-install: ## Install locked dependencies for the Cloudflare Worker adapter
	cd deploy/cloudflare/worker && $(PNPM) install --frozen-lockfile

worker-check: ## Run lint, format, and type checks for the Cloudflare Worker adapter
	cd deploy/cloudflare/worker && $(PNPM) run check

gateway-contract-test: $(if $(OWLSPACE_GATEWAY_BIN),,web-build) ## Run the shared Gateway contract against Rust and local Wrangler
ifeq ($(OWLSPACE_GATEWAY_BIN),)
	cargo build --locked --package owlspace-server --bin owlspace-server
endif
	cd deploy/cloudflare/worker && OWLSPACE_GATEWAY_BIN="$(abspath $(or $(OWLSPACE_GATEWAY_BIN),$(or $(CARGO_TARGET_DIR),target)/debug/owlspace-server))" $(PNPM) test

site-install: ## Install locked dependencies for the public site
	cd site && $(PNPM) install --frozen-lockfile

site-dev: ## Start the public site local development server
	cd site && $(PNPM) dev

site-check: ## Run type, lint, and format checks for the public site
	cd site && $(PNPM) check

site-build: ## Build the public site and validate the Cloudflare Worker bundle
	cd site && $(PNPM) build
	cd site && $(PNPM) check:worker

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

check: lint lint-workflows test-scripts migrations-check compose-check rust-check contracts-check web-check worker-check site-check site-build ## Run all local checks (run make test-pg for Docker PG tests)
