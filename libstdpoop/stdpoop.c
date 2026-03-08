/*
 * libstdpoop — LD_PRELOAD / DYLD_INSERT_LIBRARIES interposer for fd 3 → poopd
 *
 * Usage:
 *   Linux:  LD_PRELOAD=./libstdpoop.so STDPOOP_TARGET=/dev/stdpoop your_app
 *   macOS:  DYLD_INSERT_LIBRARIES=./libstdpoop.dylib STDPOOP_TARGET=/dev/stdpoop your_app
 *
 * Intercepts write(2) and writev(2) on fd 3 (configurable via STDPOOP_FD).
 * Tees data to the stdpoop target while the original call proceeds unchanged.
 *
 * Configuration (env vars):
 *   STDPOOP_FD       — fd to intercept (default: 3)
 *   STDPOOP_TARGET   — path to write tee'd data (default: /dev/stdpoop)
 *
 * Build:
 *   cc -shared -fPIC -o libstdpoop.so stdpoop.c -ldl   (Linux)
 *   cc -shared -fPIC -o libstdpoop.dylib stdpoop.c     (macOS)
 */

#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdlib.h>
#include <sys/uio.h>
#include <unistd.h>

/* Resolved at constructor time — safe before any application write(). */
static ssize_t (*real_write)(int fd, const void *buf, size_t count);
static ssize_t (*real_writev)(int fd, const struct iovec *iov, int iovcnt);
static int tee_fd = -1;
static int intercept_fd = 3;

__attribute__((constructor))
static void stdpoop_init(void)
{
    real_write = (ssize_t (*)(int, const void *, size_t))dlsym(RTLD_NEXT, "write");
    real_writev = (ssize_t (*)(int, const struct iovec *, int))dlsym(RTLD_NEXT, "writev");

    const char *env_fd = getenv("STDPOOP_FD");
    if (env_fd) {
        int fd = atoi(env_fd);
        if (fd >= 0)
            intercept_fd = fd;
    }

    const char *target = getenv("STDPOOP_TARGET");
    if (!target || !target[0])
        target = "/dev/stdpoop";

    tee_fd = open(target, O_WRONLY | O_APPEND | O_CLOEXEC);
    /* If open fails, tee_fd stays -1 and we silently skip tee'ing. */
}

static ssize_t stdpoop_write(int fd, const void *buf, size_t count)
{
    if (!real_write)
        return -1;

    /* Tee to stdpoop target. Best-effort, never interfere with the app. */
    if (fd == intercept_fd && tee_fd >= 0) {
        const char *p = (const char *)buf;
        size_t remaining = count;
        while (remaining > 0) {
            ssize_t n = real_write(tee_fd, p, remaining);
            if (n <= 0)
                break;
            p += n;
            remaining -= (size_t)n;
        }
    }

    return real_write(fd, buf, count);
}

static ssize_t stdpoop_writev(int fd, const struct iovec *iov, int iovcnt)
{
    if (!real_writev)
        return -1;

    /* Tee each iov segment individually. Best-effort. */
    if (fd == intercept_fd && tee_fd >= 0) {
        for (int i = 0; i < iovcnt; i++) {
            const char *p = (const char *)iov[i].iov_base;
            size_t remaining = iov[i].iov_len;
            while (remaining > 0) {
                ssize_t n = real_write(tee_fd, p, remaining);
                if (n <= 0)
                    break;
                p += n;
                remaining -= (size_t)n;
            }
        }
    }

    return real_writev(fd, iov, iovcnt);
}

/*
 * Platform interposition.
 * macOS: dyld __interpose section (no DYLD_FORCE_FLAT_NAMESPACE needed).
 * Linux: shadow libc's write via LD_PRELOAD.
 */
#ifdef __APPLE__

typedef struct {
    const void *replacement;
    const void *replacee;
} interpose_t;

__attribute__((used, section("__DATA,__interpose")))
static interpose_t interposers[] = {
    { (const void *)stdpoop_write, (const void *)write },
    { (const void *)stdpoop_writev, (const void *)writev },
};

#else /* Linux */

ssize_t write(int fd, const void *buf, size_t count)
{
    return stdpoop_write(fd, buf, count);
}

ssize_t writev(int fd, const struct iovec *iov, int iovcnt)
{
    return stdpoop_writev(fd, iov, iovcnt);
}

#endif
