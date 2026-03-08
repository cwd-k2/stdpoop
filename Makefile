.PHONY: build test lint fmt fmt-check clean docker-build docker-check docker-test docker-test-sigterm demo dev

# ── Local (inside dev container) ──────────────────────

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

# ── Docker ────────────────────────────────────────────

BUILDER_IMG := stdpoop-builder
RUNTIME_IMG := stdpoop

docker-build:
	docker build -t $(RUNTIME_IMG) .
	docker build --target builder -t $(BUILDER_IMG) .

docker-check: docker-build
	@echo "=== fmt ==="
	docker run --rm $(BUILDER_IMG) cargo fmt --all -- --check
	@echo "=== clippy ==="
	docker run --rm $(BUILDER_IMG) cargo clippy --all-targets -- -D warnings
	@echo "=== test ==="
	docker run --rm $(BUILDER_IMG) cargo test --all

docker-test: docker-build
	@echo "=== smoke test ==="
	@rm -rf /tmp/stdpoop-test && mkdir -p /tmp/stdpoop-test
	echo "hello stdpoop" | docker run --rm -i -v /tmp/stdpoop-test:/var/spool/stdpoop $(RUNTIME_IMG)
	@docker run --rm -v /tmp/stdpoop-test:/var/spool/stdpoop --entrypoint sh $(RUNTIME_IMG) \
		-c 'poopcat $$(find /var/spool/stdpoop -name "*.zst" | head -1)'
	@echo "=== passed ==="

docker-test-libstdpoop:
	@echo "=== libstdpoop LD_PRELOAD test ==="
	docker run --rm \
		-v $(CURDIR)/libstdpoop:/libstdpoop:ro \
		gcc:latest bash -c 'set -ex; \
		cd /tmp; \
		cp /libstdpoop/*.c .; \
		gcc -shared -fPIC -O2 -o libstdpoop.so stdpoop.c -ldl; \
		gcc -O2 -o test_write3 test_write3.c; \
		FIFO=/tmp/stdpoop-fifo; \
		mkfifo $$FIFO; \
		cat $$FIFO > /tmp/output & \
		sleep 0.2; \
		LD_PRELOAD=./libstdpoop.so STDPOOP_TARGET=$$FIFO ./test_write3 3>/dev/null; \
		sleep 0.3; \
		OUTPUT=$$(cat /tmp/output); \
		rm -f $$FIFO /tmp/output; \
		[ "$$OUTPUT" = "hello from fd 3" ] && echo "PASS: LD_PRELOAD tee verified via FIFO"'

docker-test-sigterm: docker-build
	@echo "=== SIGTERM smoke test ==="
	@docker run --rm \
		-v $(CURDIR)/tests:/tests:ro \
		--entrypoint sh $(RUNTIME_IMG) /tests/sigterm-smoke.sh

demo: docker-build
	@echo "=== noisy-server demo (5 sec) ==="
	docker run --rm \
		-v $(CURDIR)/examples:/examples \
		-v /tmp/stdpoop-demo:/var/spool/stdpoop \
		--entrypoint bash $(BUILDER_IMG) -c '\
		export PATH="/src/target/release:$$PATH"; \
		timeout 5 bash /examples/noisy-server.sh 2>/dev/null \
			| poopd --spool /var/spool/stdpoop --rotate-sec 60; \
		echo ""; \
		echo "=== spool contents ==="; \
		find /var/spool/stdpoop -name "*.poop.zst" -ls; \
		echo ""; \
		echo "=== sample output ==="; \
		for f in $$(find /var/spool/stdpoop -name "*.poop.zst"); do \
			poopcat "$$f"; \
		done | head -20; \
		echo ""; \
		echo "=== $$(find /var/spool/stdpoop -name "*.poop.zst" -exec sh -c "poopcat \"{}\"" \; | wc -l) lines composted ==="'

# ── Development shell ─────────────────────────────────

dev:
	docker compose --profile dev up -d dev
	docker compose exec dev bash
