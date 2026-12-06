.DEFAULT_GOAL := help

PRE_COMMIT ?= pre-commit
PNPM ?= pnpm
PYTHON ?= python3

.PHONY: help install format lint lint-workflows test-scripts site-install site-dev site-check site-build check

help: ## Show available targets
	@awk 'BEGIN {FS = ":.*## "; printf "Usage: make <target> [PRE_COMMIT=command]\n\nTargets:\n"} /^[a-zA-Z_-]+:.*## / {printf "  %-16s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

install: ## Install pre-commit and initialize its hook environments
	$(PRE_COMMIT) install --install-hooks

format: ## Apply fixes using pre-commit hooks
	@printf 'Running pre-commit formatters and checks. Review any fixes and rerun.\n'
	$(PRE_COMMIT) run --all-files

lint: ## Run repository checks, including Markdown links and anchors
	$(PRE_COMMIT) run --all-files --show-diff-on-failure

lint-workflows: ## Validate GitHub Actions workflows with actionlint in Docker
	docker run --rm -v "$$PWD:/repo" -w /repo rhysd/actionlint:1.7.12

test-scripts: ## Run repository tooling script tests
	$(PYTHON) scripts/test_validate_pr_title.py

site-install: ## Install locked dependencies for the public site
	$(PNPM) --dir site install --frozen-lockfile

site-dev: ## Start the public site local development server
	$(PNPM) --dir site dev

site-check: ## Run type, lint, and format checks for the public site
	$(PNPM) --dir site check

site-build: ## Build the public site and validate the Cloudflare Worker bundle
	$(PNPM) --dir site build
	$(PNPM) --dir site check:worker

check: lint lint-workflows test-scripts site-check site-build ## Run all local repository, workflow, script, and site checks
