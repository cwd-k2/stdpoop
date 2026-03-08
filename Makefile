.PHONY: build test lint fmt clean docker-build docker-test dev

build:
	cargo build --release --all

test:
	cargo test --all

lint:
	cargo clippy --all-targets -- -D warnings

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

clean:
	cargo clean

# Docker
docker-build:
	docker build -t stdpoop .

docker-test: docker-build
	@echo "=== smoke test ==="
	echo "hello stdpoop" | docker run --rm -i -v /tmp/stdpoop-test:/var/spool/stdpoop stdpoop
	docker run --rm -v /tmp/stdpoop-test:/var/spool/stdpoop --entrypoint poopcat stdpoop /var/spool/stdpoop

# Development container
dev:
	docker compose --profile dev up -d dev
	docker compose exec dev bash
