// Apple Silicon benchmark probe. dyld binds calls from this image to the originals.
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <time.h>
#include <unistd.h>

struct metric { uint64_t calls, ns, bytes, max_ns, errors; };
struct commit_io { struct metric write, pwrite, fullfsync, fsync; };
static _Thread_local struct commit_io io;
static _Thread_local int active;

void nd_commit_io_begin(void) {
    io = (struct commit_io){0};
    active = 1;
}

void nd_commit_io_end(struct commit_io *out) {
    active = 0;
    *out = io;
}

static uint64_t now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }

static void record(struct metric *m, uint64_t start, ssize_t rc) {
    int saved = errno;
    uint64_t elapsed = now() - start;
    m->calls++;
    m->ns += elapsed;
    if (elapsed > m->max_ns) m->max_ns = elapsed;
    if (rc < 0) m->errors++;
    else m->bytes += (uint64_t)rc;
    errno = saved;
}

static ssize_t timed_write(int fd, const void *buf, size_t len) {
    if (!active) return write(fd, buf, len);
    uint64_t start = now();
    ssize_t rc = write(fd, buf, len);
    record(&io.write, start, rc);
    return rc;
}

static ssize_t timed_pwrite(int fd, const void *buf, size_t len, off_t offset) {
    if (!active) return pwrite(fd, buf, len, offset);
    uint64_t start = now();
    ssize_t rc = pwrite(fd, buf, len, offset);
    record(&io.pwrite, start, rc);
    return rc;
}

static int timed_fsync(int fd) {
    if (!active) return fsync(fd);
    uint64_t start = now();
    int rc = fsync(fd);
    record(&io.fsync, start, rc);
    return rc;
}

int nd_fullfsync(int fd) {
    if (!active) return fcntl(fd, F_FULLFSYNC, 0);
    uint64_t start = now();
    int rc = fcntl(fd, F_FULLFSYNC, 0);
    record(&io.fullfsync, start, rc);
    return rc;
}

// Forward other variadic fcntl commands with all registers and stack arguments intact.
_Static_assert(F_FULLFSYNC == 51, "check the arm64 trampoline command");
extern int nd_fcntl(int, int, ...);
__asm__(".text\n.p2align 2\n_nd_fcntl:\ncmp w1, #51\nb.ne 1f\nb _nd_fullfsync\n1: b _fcntl");

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement, *original; } hooks[] = {
    {timed_write, write}, {timed_pwrite, pwrite}, {timed_fsync, fsync}, {nd_fcntl, fcntl}
};
