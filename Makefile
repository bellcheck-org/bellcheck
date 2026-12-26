.PHONY: build test lint check demo demo-live

CARGO ?= cargo

build:
	$(CARGO) build --workspace

test:
	$(CARGO) test --workspace

lint:
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --workspace --all-targets -- -D warnings

check: lint test

demo:
	./scripts/demo.sh

demo-live:
	./scripts/deploy-fixtures.sh
