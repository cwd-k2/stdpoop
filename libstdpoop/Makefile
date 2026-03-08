UNAME := $(shell uname)

ifeq ($(UNAME), Darwin)
  SONAME  := libstdpoop.dylib
  LDFLAGS :=
  PRELOAD_VAR := DYLD_INSERT_LIBRARIES
else
  SONAME  := libstdpoop.so
  LDFLAGS := -ldl
  PRELOAD_VAR := LD_PRELOAD
endif

CFLAGS := -Wall -Wextra -O2 -fPIC

.PHONY: all clean test

all: $(SONAME)

$(SONAME): stdpoop.c
	$(CC) -shared $(CFLAGS) -o $@ $< $(LDFLAGS)

test_write3: test_write3.c
	$(CC) $(CFLAGS) -o $@ $<

clean:
	rm -f libstdpoop.so libstdpoop.dylib test_write3

# NOTE: On macOS with SIP, DYLD_INSERT_LIBRARIES is stripped from
# system-protected and sandboxed processes. Run tests in Docker (Linux)
# or on macOS with SIP disabled for full coverage.
test: $(SONAME) test_write3
	@echo "=== libstdpoop smoke test ==="
ifeq ($(UNAME), Darwin)
	@echo "SKIP: DYLD_INSERT_LIBRARIES is restricted by macOS SIP."
	@echo "  Run 'make docker-test' or test on Linux for full coverage."
else
	@FIFO=$$(mktemp -u /tmp/stdpoop-test.XXXXXX) && \
	mkfifo $$FIFO && \
	cat $$FIFO > /tmp/stdpoop-test-output & CAT_PID=$$! ; \
	sleep 0.1 ; \
	$(PRELOAD_VAR)=./$(SONAME) STDPOOP_TARGET=$$FIFO ./test_write3 3>/dev/null ; \
	sleep 0.2 ; \
	kill $$CAT_PID 2>/dev/null ; wait $$CAT_PID 2>/dev/null ; \
	OUTPUT=$$(cat /tmp/stdpoop-test-output) ; \
	rm -f $$FIFO /tmp/stdpoop-test-output ; \
	if [ "$$OUTPUT" = "hello from fd 3" ]; then \
	  echo "PASS: tee'd data received via FIFO" ; \
	else \
	  echo "FAIL: expected 'hello from fd 3', got '$$OUTPUT'" ; exit 1 ; \
	fi
endif

docker-test:
	docker run --rm -v "$(CURDIR):/src" -w /src gcc:latest \
	  sh -c 'make clean && make SONAME=libstdpoop.so LDFLAGS=-ldl && make test'
