.DEFAULT_GOAL := help

PRE_COMMIT ?= pre-commit

.PHONY: help install format lint lint-workflows
help:
	@printf 'Usage: make <target> [PRE_COMMIT=command]\n\n'
	@printf '  install         Install pre-commit and initialize its hook environments\n'
	@printf '  format          Apply fixes using pre-commit hooks\n'
	@printf '  lint            Run pre-commit checks and validate Markdown links\n'
	@printf '  lint-workflows  Validate GitHub Actions workflows with Docker\n'

install:
	$(PRE_COMMIT) install --install-hooks

format:
	@printf 'Running pre-commit formatters and checks. Review any fixes and rerun.\n'
	$(PRE_COMMIT) run --all-files

lint:
	$(PRE_COMMIT) run --all-files --show-diff-on-failure
	python3 scripts/check_markdown_links.py

lint-workflows:
	docker run --rm -v "$$PWD:/repo" -w /repo rhysd/actionlint:1.7.12
