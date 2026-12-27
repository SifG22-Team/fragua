// Soporte mínimo de Fragua: memoria, avisos de error, consola y archivos.
#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <math.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <fcntl.h>
#include <io.h>
#include <direct.h>
#define write _write
#define isatty _isatty
#else
#include <dirent.h>
#include <signal.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/time.h>
#include <ucontext.h>
#include <unistd.h>
#endif
#ifdef FRAGUA_DEBUG
// Un texto vacío puede no tener dirección, y C no deja pasársela a estas funciones ni para cero
// letras. Los sistemas no lo vigilan igual: así se ve en todos.
static inline void *some(const void *p) { if (!p) __builtin_trap(); return (void *)p; }
#define memcpy(a, b, n) memcpy(some(a), some(b), n)
#define memmove(a, b, n) memmove(some(a), some(b), n)
#define memcmp(a, b, n) memcmp(some(a), some(b), n)
#define memchr(a, c, n) memchr(some(a), c, n)
#define memset(a, c, n) memset(some(a), c, n)
#endif

typedef int64_t i64;
// Igual que `struct String` en std/core.fra.
typedef struct { uint8_t *ptr; i64 len, cap; } Str;

#define COLD __attribute__((cold, noinline, noreturn))

static int spanish = 1;
static const char *tr(const char *es, const char *en) { return spanish ? es : en; }
void rt_out_all(void);

// ---- memoria: listas por tamaño para lo pequeño, malloc para lo grande ----
// Con hilos cada uno tiene las suyas, así que reservar nunca espera a nadie. El
// compilador solo elige esa versión si el programa los usa.
#ifdef FRAGUA_THREADS
#define PER_THREAD _Thread_local
#else
#define PER_THREAD
#endif
#define SMALL 1024
#define CLASSES (SMALL / 16 + 1)
static PER_THREAD void *free_list[CLASSES];
static PER_THREAD uint8_t *bump, *bump_end;
#ifdef FRAGUA_THREADS
static void *from_depot(i64 c);
static void only_me(void);
#else
static void only_me(void) {}
#endif

// Probando con valores inventados la memoria está limitada, y agotarla no es un fallo.
static int limited;
static void no_room(void);
COLD static void oom(void) {
    only_me();
    if (limited) no_room();
    rt_out_all();
    fputs(tr("fragua: no queda memoria\n", "fragua: out of memory\n"), stderr);
    exit(101);
}
COLD void rt_too_big(void) {
    only_me();
    if (limited) no_room();
    rt_out_all();
    fputs(tr("error: esa cantidad de elementos no cabe en la memoria\n", "error: that many elements cannot fit in memory\n"), stderr);
    exit(101);
}
__attribute__((noinline)) static void *refill(i64 n) {
#ifdef FRAGUA_THREADS
    void *d = from_depot(n >> 4);
    if (d) return d;
#endif
    if (bump_end - bump < n) {
        size_t chunk = 1 << 20;
        bump = malloc(chunk);
        if (!bump) oom();
        bump_end = bump + chunk;
    }
    void *p = bump;
    bump += n;
    return p;
}
#ifdef FRAGUA_DEBUG
// Modo de vigilancia: cada bloque lleva su tamaño y una marca, y nunca se reutiliza.
typedef struct { i64 size; uint64_t mark; } Head;
#define LIVE 0x5AFE5AFE5AFE5AFEull
#define DEAD 0xDEADDEADDEADDEADull
static _Atomic i64 live_blocks, live_bytes;
COLD static void broken(const char *m) { only_me(); rt_out_all(); fprintf(stderr, "MEMORIA: %s\n", m); exit(102); }
// Con FRAGUA_GUARD=1, cada bloque va en páginas suyas, pegado al final: tocar uno ya liberado o
// pasarse por detrás corta el programa en ese instante. Su cabecera está en la página de antes.
#ifdef _WIN32
#define PAGE 4096
#else
#define PAGE 16384
#endif
#define REGION ((uintptr_t)1 << 37)
// Con tope de memoria, para no dejar sin ella al equipo. Y Linux solo admite unos miles de trozos con
// permisos distintos. Lo que pasa del tope va por el camino normal.
#define GUARD_BYTES ((i64)256 << 20)
#ifdef _WIN32
#define GUARDS 1000000
#else
#define GUARDS 12000
#endif
static _Atomic i64 guard_bytes;
static char *region;
static _Atomic uintptr_t region_used;
static _Atomic i64 guards;
static i64 inner(i64 n) { return n < 1 ? PAGE : (n + PAGE - 1) / PAGE * PAGE; }
static int guarded(void *p) { return region && (uintptr_t)p - (uintptr_t)region < REGION; }
static Head *head_of(void *p) { return guarded(p) ? (Head *)(((uintptr_t)p & ~(uintptr_t)(PAGE - 1)) - PAGE) : (Head *)p - 1; }
static void *guard_alloc(i64 n) {
    static int ready;
    if (!ready) {
        ready = 1;
        if (getenv("FRAGUA_GUARD")) {
#ifdef _WIN32
            region = VirtualAlloc(0, REGION, MEM_RESERVE, PAGE_NOACCESS);
#else
            region = mmap(0, REGION + PAGE, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
            region = region == MAP_FAILED ? 0 : (char *)(((uintptr_t)region + PAGE - 1) & ~(uintptr_t)(PAGE - 1));
#endif
            if (!region) oom();
        }
    }
    if (!region || guards >= GUARDS || n > GUARD_BYTES) return 0;
    i64 k = inner(n);
    if (atomic_fetch_add(&guard_bytes, k + PAGE) > GUARD_BYTES) { guard_bytes -= k + PAGE; return 0; }
    guards++;
    i64 used = n < 1 ? 16 : (n + 15) / 16 * 16;
    uintptr_t at = atomic_fetch_add(&region_used, (uintptr_t)k + 2 * PAGE);
    if (at + k + 2 * PAGE > REGION) return 0;
    char *b = region + at;
#ifdef _WIN32
    if (!VirtualAlloc(b, k + PAGE, MEM_COMMIT, PAGE_READWRITE)) oom();
#else
    if (mprotect(b, k + PAGE, PROT_READ | PROT_WRITE)) oom();
#endif
    return b + PAGE + k - used;
}
static void guard_free(void *p, i64 n) {
    // La cabecera se queda, para reconocer una doble liberación.
    guard_bytes -= inner(n);
    char *b = (char *)((uintptr_t)p & ~(uintptr_t)(PAGE - 1));
#ifdef _WIN32
    VirtualFree(b, inner(n), MEM_DECOMMIT);
#else
    mprotect(b, inner(n), PROT_NONE);
    madvise(b, inner(n), MADV_DONTNEED);
#endif
}
void *rt_alloc(i64 n) {
    void *p = guard_alloc(n);
    if (!p) { Head *h = malloc(sizeof *h + n); if (!h) oom(); p = h + 1; }
    Head *h = head_of(p);
    h->size = n;
    h->mark = LIVE;
    live_blocks++;
    live_bytes += n;
    memset(p, 0xCD, n);
    return p;
}
void rt_free(void *p, i64 n) {
    if (!p) return;
    Head *h = head_of(p);
    if (h->mark == DEAD) broken("liberado dos veces");
    if (h->mark != LIVE) broken("liberado algo que no es un bloque");
    if (h->size != n) broken("liberado con otro tamaño");
    h->mark = DEAD;
    if (guarded(p)) guard_free(p, n);
    else memset(p, 0xDD, n);
    live_blocks--;
    live_bytes -= n;
}
void *rt_realloc(void *p, i64 old, i64 n) {
    void *q = rt_alloc(n);
    if (p) { memcpy(q, p, old < n ? old : n); rt_free(p, old); }
    return q;
}
static void leaks(void) {
    if (live_blocks) { fprintf(stderr, "MEMORIA: quedan %lld bloques (%lld bytes)\n", (long long)live_blocks, (long long)live_bytes); exit(102); }
}
#else
static void leaks(void) {}
void *rt_alloc(i64 n) {
    if (__builtin_expect(n <= SMALL, 1)) {
        i64 c = (n + 15) >> 4;
        void *p = free_list[c];
        if (__builtin_expect(p != 0, 1)) {
            free_list[c] = *(void **)p;
            return p;
        }
        return refill(c << 4);
    }
    void *p = malloc(n);
    if (!p) oom();
    return p;
}
void rt_free(void *p, i64 n) {
    if (!p) return;
    if (__builtin_expect(n <= SMALL, 1)) {
        i64 c = (n + 15) >> 4;
        *(void **)p = free_list[c];
        free_list[c] = p;
    } else free(p);
}
void *rt_realloc(void *p, i64 old, i64 n) {
    if (!p) return rt_alloc(n);
    if (old > SMALL && n > SMALL) {
        p = realloc(p, n);
        if (!p) oom();
        return p;
    }
    if (old <= SMALL && (old + 15) >> 4 == (n + 15) >> 4) return p;
    void *q = rt_alloc(n);
    memcpy(q, p, old < n ? old : n);
    rt_free(p, old);
    return q;
}
#endif

static inline void put(Str *s, const void *p, i64 n) {
    if (n <= 0) return;
    if (s->cap - s->len < n) {
        i64 c = s->cap * 2 > s->len + n ? s->cap * 2 : s->len + n;
        if (c < 32) c = 32;
        s->ptr = rt_realloc(s->ptr, s->cap, c);
        s->cap = c;
    }
    memcpy(s->ptr + s->len, p, n);
    s->len += n;
}

// ---- consola ----
static Str out, err;
static int out_tty;
#ifdef FRAGUA_THREADS
#ifdef _WIN32
typedef SRWLOCK Lock;
typedef CONDITION_VARIABLE Cond;
#define LOCK_INIT SRWLOCK_INIT
#define COND_INIT CONDITION_VARIABLE_INIT
static void lock(Lock *l) { AcquireSRWLockExclusive(l); }
static void unlock(Lock *l) { ReleaseSRWLockExclusive(l); }
static void sleep_on(Cond *c, Lock *l) { SleepConditionVariableSRW(c, l, INFINITE, 0); }
static void wake_all(Cond *c) { WakeAllConditionVariable(c); }
#else
#include <pthread.h>
typedef pthread_mutex_t Lock;
typedef pthread_cond_t Cond;
#define LOCK_INIT PTHREAD_MUTEX_INITIALIZER
#define COND_INIT PTHREAD_COND_INITIALIZER
static void lock(Lock *l) { pthread_mutex_lock(l); }
static void unlock(Lock *l) { pthread_mutex_unlock(l); }
static void sleep_on(Cond *c, Lock *l) { pthread_cond_wait(c, l); }
static void wake_all(Cond *c) { pthread_cond_broadcast(c); }
#endif
static Lock out_lock = LOCK_INIT, depot_lock = LOCK_INIT, job_lock = LOCK_INIT, end_lock = LOCK_INIT;
static Cond job_new = COND_INIT, job_left = COND_INIT;

// Al fallar o salir, solo un hilo da el mensaje; los demás se quedan esperando.
static void only_me(void) {
    static PER_THREAD int mine;
    if (!mine) { mine = 1; lock(&end_lock); }
}

// Memoria libre que pasa de unos hilos a otros. Cada lote es una lista de bloques cuya
// segunda palabra apunta al lote siguiente.
static void *_Atomic depot[CLASSES];
static void *from_depot(i64 c) {
    if (!atomic_load_explicit(&depot[c], memory_order_relaxed)) return 0;
    lock(&depot_lock);
    void **p = depot[c];
    if (p) depot[c] = p[1];
    unlock(&depot_lock);
    if (p) free_list[c] = p[0];
    return p;
}
static void give_back(void) {
    lock(&depot_lock);
    for (i64 c = 1; c < CLASSES; c++) {
        void **p = free_list[c];
        if (!p) continue;
        p[1] = depot[c];
        depot[c] = p;
        free_list[c] = 0;
    }
    unlock(&depot_lock);
}

// Un trabajo es una función y un rango; quien está libre va cogiendo trozos.
typedef struct Job {
    void (*f)(void *, i64, i64);
    void *env;
    i64 n, grain;
    _Atomic i64 next;
    _Atomic int users;
    struct Job *up;
} Job;
static Job *_Atomic jobs;
static int workers = -1;

static void run_job(Job *j) {
    for (;;) {
        i64 a = atomic_fetch_add(&j->next, j->grain);
        if (a >= j->n) return;
        j->f(j->env, a, j->n - a < j->grain ? j->n : a + j->grain);
    }
}
static void end_lines(void);
static void guard_stack(void);
static inline void breathe(void) {
#if defined(__aarch64__)
    __asm__ volatile("isb");
#elif defined(__x86_64__)
    __builtin_ia32_pause();
#endif
}
static void worker(void) {
    guard_stack();
    int spins = 0;
    lock(&job_lock);
    for (;;) {
        Job *j = jobs;
        while (j && j->next >= j->n) j = j->up;
        if (!j) {
            // Espera un momento despierto: los trabajos suelen venir seguidos.
            if (spins < 200) {
                unlock(&job_lock);
                for (int i = 0; i < 50 && !jobs; i++) breathe();
                spins++;
                lock(&job_lock);
            } else sleep_on(&job_new, &job_lock);
            continue;
        }
        spins = 0;
        j->users++;
        unlock(&job_lock);
        run_job(j);
        end_lines();
        give_back();
        lock(&job_lock);
        if (--j->users == 0) wake_all(&job_left);
    }
}
#ifdef _WIN32
static DWORD WINAPI start(void *p) { worker(); return 0; }
#else
static void *start(void *p) { worker(); return 0; }
#endif
static void hire(void) {
    const char *e = getenv("FRAGUA_THREADS");
    int n = e ? atoi(e) : 0;
#ifdef _WIN32
    if (n < 1) n = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    if (n > 256) n = 256;
    workers = 0;
    for (int i = 1; i < n; i++) {
        HANDLE h = CreateThread(0, (size_t)256 << 20, start, 0, STACK_SIZE_PARAM_IS_A_RESERVATION, 0);
        if (h) { CloseHandle(h); workers++; }
    }
#else
    if (n < 1) n = sysconf(_SC_NPROCESSORS_ONLN);
    if (n > 256) n = 256;
    workers = 0;
    pthread_attr_t a;
    pthread_attr_init(&a);
    pthread_attr_setstacksize(&a, (size_t)256 << 20);
    for (int i = 1; i < n; i++) {
        pthread_t t;
        if (!pthread_create(&t, &a, start, 0)) { pthread_detach(t); workers++; }
    }
#endif
}
static void ready(void) {
    if (__atomic_load_n(&workers, __ATOMIC_ACQUIRE) >= 0) return;
    lock(&job_lock);
    if (workers < 0) hire();
    unlock(&job_lock);
}
i64 rt_threads(void) { ready(); return workers + 1; }
void rt_par(void (*f)(void *, i64, i64), void *env, i64 n, i64 grain) {
    if (n <= 0) return;
    if (grain < 1) grain = 1;
    if (n > grain) ready();
    if (n <= grain || !workers) { f(env, 0, n); return; }
    give_back();
    Job j = { .f = f, .env = env, .n = n, .grain = grain };
    lock(&job_lock);
    j.up = jobs;
    jobs = &j;
    unlock(&job_lock);
    wake_all(&job_new);
    run_job(&j);
    // Ya no quedan trozos: se retira y se espera a quien siga con el suyo.
    lock(&job_lock);
    if (jobs == &j) jobs = j.up;
    else { Job *q = jobs; while (q->up != &j) q = q->up; q->up = j.up; }
    unlock(&job_lock);
    for (int i = 0; i < 2000 && j.users; i++) breathe();
    lock(&job_lock);
    while (j.users) sleep_on(&job_left, &job_lock);
    unlock(&job_lock);
}
#else
i64 rt_threads(void) { return 1; }
#endif

static void write_all(int fd, Str *s) {
    i64 i = 0;
    while (i < s->len) {
        i64 n = s->len - i;
        int r = write(fd, s->ptr + i, n > 1 << 20 ? 1 << 20 : (unsigned)n);
        if (r <= 0) break;
        i += r;
    }
    s->len = 0;
}
void rt_out_all(void) { write_all(1, &out); }
#ifdef FRAGUA_THREADS
// Cada hilo prepara su línea aparte y la entrega entera.
static PER_THREAD Str my_out, my_err;
Str *rt_out(void) { return &my_out; }
Str *rt_err(void) { return &my_err; }
void rt_out_flush(void) {
    lock(&out_lock);
    put(&out, my_out.ptr, my_out.len);
    my_out.len = 0;
    if (out_tty || out.len > 1 << 16) rt_out_all();
    unlock(&out_lock);
}
void rt_err_flush(void) {
    lock(&out_lock);
    rt_out_all();
    write_all(2, &my_err);
    unlock(&out_lock);
}
static void end_lines(void) {
    if (my_out.cap) rt_free(my_out.ptr, my_out.cap);
    if (my_err.cap) rt_free(my_err.ptr, my_err.cap);
    my_out = my_err = (Str){0};
}
#else
Str *rt_out(void) { return &out; }
Str *rt_err(void) { return &err; }
void rt_out_flush(void) { if (out_tty || out.len > 1 << 16) rt_out_all(); }
void rt_err_flush(void) { rt_out_all(); write_all(2, &err); }
static void end_lines(void) {}
#endif

// ---- avisos ----
// Al probar con valores inventados: los números sorteados en este caso.
static struct { i64 *v, n, cap, at, seen, ready; int on, replay, inside, none, voids; uint64_t seed; char *next; } probe;
static void probe_dump(void) {
    if (!probe.on) return;
    fprintf(stderr, "\1k %lld\n\1d", (long long)probe.seen);
    for (i64 i = 0; i < (probe.replay && probe.at < probe.n ? probe.at : probe.n); i++) fprintf(stderr, " %lld", (long long)probe.v[i]);
    fputs("\n", stderr);
}
COLD static void die(const char *loc) {
    // Aún se estaba calculando lo que pide la función: el caso no vale.
    if (limited && probe.on && !probe.inside) {
        fprintf(stderr, "\n\1k %lld\n\1r %lld\n", (long long)probe.seen, (long long)probe.ready);
        exit(75);
    }
    fprintf(stderr, "\n  %s %s\n", tr("en", "at"), loc);
    probe_dump();
    exit(101);
}
static void head(void) { only_me(); rt_out_all(); fputs(tr("error: ", "error: "), stderr); }
COLD static void no_room(void) {
    fprintf(stderr, "\n\1k %lld\n\1s %lld\n", (long long)probe.seen, (long long)probe.ready);
    exit(75);
}
COLD void rt_panic(Str *m, const char *loc) {
    if (limited && m->len <= 13 && m->len > 9 && !memcmp(m->ptr + m->len - 9, ": too big", 9)) no_room();
    head();
    fwrite(m->ptr, 1, m->len, stderr);
    die(loc);
}
COLD void rt_overflow(const char *loc) { head(); fputs(tr("el resultado no cabe en el tipo del número", "the result does not fit in the number type"), stderr); die(loc); }
COLD void rt_cast(const char *loc) { head(); fputs(tr("«as»: el valor no cabe en el tipo nuevo (usa «as%» para recortarlo)", "`as`: the value does not fit in the new type (use `as%` to wrap)"), stderr); die(loc); }
COLD void rt_div_zero(const char *loc) { head(); fputs(tr("división entre cero", "division by zero"), stderr); die(loc); }
COLD void rt_requires(const char *loc) { head(); fputs(tr("no se cumple lo que pide la función (requires)", "precondition failed (requires)"), stderr); die(loc); }
COLD void rt_ensures(const char *loc) { head(); fputs(tr("la función no cumple lo que promete (ensures)", "postcondition failed (ensures)"), stderr); if (probe.on) fputs("\n\1e", stderr); die(loc); }
COLD void rt_law(const char *name, const char *loc) { head(); fprintf(stderr, tr("%s deja de cumplir lo que promete (requires)", "%s no longer satisfies what it promises (requires)"), name); if (probe.on) fputs("\n\1e", stderr); die(loc); }
COLD void rt_bounds(i64 i, i64 n, const char *loc) { head(); fprintf(stderr, tr("posición %lld fuera de la lista, que tiene %lld elementos", "index %lld out of bounds, length is %lld"), (long long)i, (long long)n); die(loc); }
COLD void rt_slice(i64 a, i64 b, i64 n, const char *loc) { head(); fprintf(stderr, tr("el trozo %lld..%lld no cabe: solo hay %lld elementos", "slice %lld..%lld out of range, length is %lld"), (long long)a, (long long)b, (long long)n); die(loc); }
COLD void rt_cut_panic(i64 i, const char *loc) { head(); fprintf(stderr, tr("el byte %lld cae en mitad de una letra", "byte %lld is in the middle of a character"), (long long)i); die(loc); }
int rt_cut(const uint8_t *p, i64 n, i64 i) { return i > 0 && i < n && (p[i] & 0xC0) == 0x80; }

// ---- texto ----
void rt_show_u64(Str *s, uint64_t v) {
    char b[20];
    int i = 20;
    do b[--i] = '0' + v % 10; while (v /= 10);
    put(s, b + i, 20 - i);
}
void rt_show_i64(Str *s, i64 v) {
    if (v < 0) put(s, "-", 1);
    rt_show_u64(s, v < 0 ? 0 - (uint64_t)v : (uint64_t)v);
}
void rt_show_char(Str *s, uint32_t c) {
    uint8_t b[4];
    int n = 1;
    if (c < 0x80) b[0] = c;
    else if (c < 0x800) { b[0] = 0xC0 | c >> 6; b[1] = 0x80 | (c & 63); n = 2; }
    else if (c < 0x10000) { b[0] = 0xE0 | c >> 12; b[1] = 0x80 | (c >> 6 & 63); b[2] = 0x80 | (c & 63); n = 3; }
    else { b[0] = 0xF0 | c >> 18; b[1] = 0x80 | (c >> 12 & 63); b[2] = 0x80 | (c >> 6 & 63); b[3] = 0x80 | (c & 63); n = 4; }
    put(s, b, n);
}
void rt_show_quoted(Str *s, const uint8_t *p, i64 n) {
    put(s, "\"", 1);
    for (i64 i = 0; i < n; i++) {
        switch (p[i]) {
        case '"': put(s, "\\\"", 2); break;
        case '\\': put(s, "\\\\", 2); break;
        case '\n': put(s, "\\n", 2); break;
        case '\t': put(s, "\\t", 2); break;
        case '\r': put(s, "\\r", 2); break;
        default: put(s, p + i, 1);
        }
    }
    put(s, "\"", 1);
}
// prec >= 0: decimales fijos; -1: lo más corto que vuelve al mismo f64; -2: ídem f32.
void rt_show_f64(Str *s, double v, int prec) {
    char b[400];
    if (isnan(v)) { put(s, "nan", 3); return; }
    if (isinf(v)) { put(s, v < 0 ? "-inf" : "inf", v < 0 ? 4 : 3); return; }
    if (prec >= 0) { put(s, b, snprintf(b, sizeof b, "%.*f", prec > 60 ? 60 : prec, v)); return; }
    for (int d = prec == -1 ? 14 : 5; d < 17; d++) {
        snprintf(b, sizeof b, "%.*e", d, v);
        if (prec == -1 ? strtod(b, 0) == v : strtof(b, 0) == (float)v) break;
    }
    char *m = b, *e = strchr(b, 'e');
    int x = atoi(e + 1);
    if (*m == '-') { put(s, "-", 1); m++; }
    char d[24];
    int n = 0;
    for (char *c = m; c < e; c++) if (*c != '.') d[n++] = *c;
    while (n > 1 && d[n - 1] == '0') n--;
    if (x < -5 || x > 15) {
        put(s, d, 1);
        if (n > 1) { put(s, ".", 1); put(s, d + 1, n - 1); }
        put(s, "e", 1);
        rt_show_i64(s, x);
    } else if (x < 0) {
        put(s, "0.", 2);
        for (int i = -1; i > x; i--) put(s, "0", 1);
        put(s, d, n);
    } else {
        for (int i = 0; i <= x; i++) put(s, i < n ? d + i : "0", 1);
        put(s, ".", 1);
        if (n > x + 1) put(s, d + x + 1, n - x - 1); else put(s, "0", 1);
    }
}
static i64 letters(const uint8_t *p, i64 n) {
    i64 c = 0;
    for (i64 i = 0; i < n; i++) c += (p[i] & 0xC0) != 0x80;
    return c;
}
// 0: a la izquierda, 1: a la derecha, 2: con ceros.
void rt_pad(Str *s, i64 start, i64 width, int mode) {
    i64 n = width - (s->len > start ? letters(s->ptr + start, s->len - start) : 0);
    if (n <= 0) return;
    for (i64 i = 0; i < n; i++) put(s, " ", 1);
    if (mode == 0) return;
    if (mode == 2 && s->ptr[start] == '-') start++;
    memmove(s->ptr + start + n, s->ptr + start, s->len - n - start);
    memset(s->ptr + start, mode == 2 ? '0' : ' ', n);
}
i64 rt_cmp(const uint8_t *a, i64 n, const uint8_t *b, i64 m) {
    // Si uno está vacío no se mira ninguno: puede no tener dirección.
    int r = n && m ? memcmp(a, b, n < m ? n : m) : 0;
    return r ? r : (n > m) - (n < m);
}
static inline uint64_t mum(uint64_t a, uint64_t b) {
    __uint128_t r = (__uint128_t)a * b;
    return (uint64_t)r ^ (uint64_t)(r >> 64);
}
static inline uint64_t r8(const uint8_t *p) { uint64_t v; memcpy(&v, p, 8); return v; }
static inline uint64_t r4(const uint8_t *p) { uint32_t v; memcpy(&v, p, 4); return v; }
uint64_t rt_hash(const uint8_t *p, i64 n, uint64_t seed) {
    const uint64_t k0 = 0xa0761d6478bd642full, k1 = 0xe7037ed1a0b428dbull;
    uint64_t a, b, h = seed ^ k0;
    if (n <= 16) {
        if (n >= 4) {
            a = r4(p) << 32 | r4(p + (n >> 3 << 2));
            b = r4(p + n - 4) << 32 | r4(p + n - 4 - (n >> 3 << 2));
        } else if (n > 0) { a = (uint64_t)p[0] << 16 | (uint64_t)p[n >> 1] << 8 | p[n - 1]; b = 0; }
        else a = b = 0;
    } else {
        i64 i = n;
        for (; i > 16; i -= 16, p += 16) h = mum(r8(p) ^ k1, r8(p + 8) ^ h);
        a = r8(p + i - 16);
        b = r8(p + i - 8);
    }
    return mum(k1 ^ (uint64_t)n, mum(a ^ k1, b ^ h));
}
double rt_parse_f64(const uint8_t *p, i64 n, i64 *ok) {
    char b[400], *e;
    *ok = 0;
    if (n <= 0 || n >= (i64)sizeof b || p[0] <= ' ') return 0;
    for (i64 i = 0; i < n; i++) if (!strchr("0123456789+-.eE", p[i]) || !p[i]) return 0;
    memcpy(b, p, n);
    b[n] = 0;
    double v = strtod(b, &e);
    *ok = e == b + n;
    return v;
}
i64 rt_find(const uint8_t *h, i64 n, const uint8_t *k, i64 m) {
    if (m == 0) return 0;
    // Un texto vacío puede no tener ni dirección: con ella no se puede ni calcular.
    if (m > n) return -1;
    for (const uint8_t *p = h, *end = h + n - m + 1; p < end; p++) {
        p = memchr(p, k[0], end - p);
        if (!p) return -1;
        if (!memcmp(p, k, m)) return p - h;
    }
    return -1;
}
i64 rt_utf8_ok(const uint8_t *p, i64 n) {
    i64 i = 0;
    while (i < n) {
        if (i + 8 <= n && !(r8(p + i) & 0x8080808080808080ull)) { i += 8; continue; }
        uint8_t c = p[i];
        int k = c < 0x80 ? 0 : c >= 0xC2 && c < 0xE0 ? 1 : (c & 0xF0) == 0xE0 ? 2 : c >= 0xF0 && c < 0xF5 ? 3 : -1;
        if (k < 0 || i + k >= n + (k == 0)) return 0;
        for (int j = 1; j <= k; j++) if ((p[i + j] & 0xC0) != 0x80) return 0;
        if ((c == 0xE0 && p[i + 1] < 0xA0) || (c == 0xED && p[i + 1] > 0x9F) || (c == 0xF0 && p[i + 1] < 0x90) || (c == 0xF4 && p[i + 1] > 0x8F)) return 0;
        i += k + 1;
    }
    return 1;
}

// ---- funciones de C ----
// Lo que escribe C sale en su sitio entre lo que escribe Fragua.
void rt_c_init(void) { setvbuf(stdout, 0, _IONBF, 0); }
void rt_c_sync(void) {
#ifdef FRAGUA_THREADS
    lock(&out_lock);
#endif
    if (out.len) rt_out_all();
#ifdef FRAGUA_THREADS
    unlock(&out_lock);
#endif
}
// Los textos de C acaban en 0: se le da una copia.
char *rt_c_in(const uint8_t *p, i64 n, const char *loc) {
    if (n && memchr(p, 0, n)) {
        head();
        fputs(tr("un texto para C no puede llevar dentro el carácter 0", "a text for C cannot contain the character 0"), stderr);
        die(loc);
    }
    char *r = malloc(n + 1);
    if (!r) oom();
    if (n) memcpy(r, p, n);
    r[n] = 0;
    return r;
}
void rt_c_out(char *p) { free(p); }
// Copia un texto de C. Lo que no sea UTF-8 se cambia por «�», para no romper nada.
void rt_c_copy(const uint8_t *p, i64 n, Str *s) {
    if (rt_utf8_ok(p, n)) { put(s, p, n); return; }
    for (i64 i = 0; i < n;) {
        int k = 1;
        while (k < 5 && (i + k > n || !rt_utf8_ok(p + i, k))) k++;
        if (k < 5) { put(s, p + i, k); i += k; }
        else { put(s, "\xEF\xBF\xBD", 3); i++; }
    }
}
i64 rt_c_text(const uint8_t *p, Str *s) {
    if (!p) return 0;
    rt_c_copy(p, strlen((const char *)p), s);
    return 1;
}

// ---- sistema ----
static int argc_;
static char **argv_;

#ifdef _WIN32
static wchar_t *wide(const uint8_t *p, i64 n) {
    int k = MultiByteToWideChar(CP_UTF8, 0, (const char *)p, (int)n, 0, 0);
    wchar_t *w = malloc((k + 1) * sizeof *w);
    if (!w) oom();
    MultiByteToWideChar(CP_UTF8, 0, (const char *)p, (int)n, w, k);
    w[k] = 0;
    return w;
}
static void narrow(Str *s, const wchar_t *w) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, 0, 0, 0, 0);
    char *b = malloc(n);
    if (!b) oom();
    WideCharToMultiByte(CP_UTF8, 0, w, -1, b, n, 0, 0);
    put(s, b, n - 1);
    free(b);
}
static FILE *open_(const uint8_t *p, i64 n, const char *m) {
    wchar_t *w = wide(p, n), wm[4] = {0};
    for (int i = 0; m[i]; i++) wm[i] = m[i];
    FILE *f = _wfopen(w, wm);
    int e = errno;
    free(w);
    errno = e;
    return f;
}
#else
static char *cstr(const uint8_t *p, i64 n) {
    char *b = malloc(n + 1);
    if (!b) oom();
    if (n) memcpy(b, p, n);
    b[n] = 0;
    return b;
}
static FILE *open_(const uint8_t *p, i64 n, const char *m) {
    char *b = cstr(p, n);
    FILE *f = fopen(b, m);
    int e = errno;
    free(b);
    errno = e;
    return f;
}
#endif

#ifdef _WIN32
// Separa la línea de órdenes con las reglas de Windows. La función del sistema está en
// shell32, y solo cargarla retrasa el arranque varios milisegundos.
static void split_args(const wchar_t *c) {
    size_t len = wcslen(c);
    argv_ = malloc((len / 2 + 2) * sizeof *argv_);
    wchar_t *w = malloc((len + 1) * sizeof *w);
    if (!argv_ || !w) oom();
    argc_ = 0;
    for (int first = 1; first || *c; first = 0) {
        size_t n = 0;
        int quoted = 0;
        while (*c && (quoted || (*c != ' ' && *c != '\t'))) {
            size_t slashes = 0;
            if (!first) while (*c == '\\') { slashes++; c++; }
            if (*c != '"') {
                while (slashes) { w[n++] = '\\'; slashes--; }
                if (*c && (quoted || (*c != ' ' && *c != '\t'))) w[n++] = *c++;
                continue;
            }
            for (size_t i = 0; i < slashes / 2; i++) w[n++] = '\\';
            if (slashes & 1) w[n++] = '"';
            else if (quoted && !first && c[1] == '"') { w[n++] = '"'; c++; }
            else quoted = !quoted;
            c++;
        }
        w[n] = 0;
        Str s = {0};
        narrow(&s, w);
        char *a = malloc(s.len + 1);
        if (!a) oom();
        if (s.len) memcpy(a, s.ptr, s.len);
        a[s.len] = 0;
        rt_free(s.ptr, s.cap);
        argv_[argc_++] = a;
        while (*c == ' ' || *c == '\t') c++;
    }
    free(w);
}
// Demasiadas llamadas anidadas: se avisa en vez de desaparecer sin decir nada.
static LONG WINAPI on_fault(EXCEPTION_POINTERS *e) {
    if (e->ExceptionRecord->ExceptionCode != EXCEPTION_STACK_OVERFLOW) return EXCEPTION_CONTINUE_SEARCH;
    write_all(1, &out);
    const char *m = tr("error: demasiadas llamadas anidadas: se ha acabado la pila\n", "error: too many nested calls: stack overflow\n");
    write(2, m, strlen(m));
    probe_dump();
    TerminateProcess(GetCurrentProcess(), 101);
    return EXCEPTION_CONTINUE_SEARCH;
}
#else
static void on_fault(int sig, siginfo_t *i, void *c) {
    const ucontext_t *u = c;
#if defined(__aarch64__)
    uintptr_t sp = u->uc_mcontext.sp;
#else
    uintptr_t sp = u->uc_mcontext.gregs[REG_RSP];
#endif
    // Solo si ha fallado junto al final de la pila; si no, que falle como siempre.
    if ((uintptr_t)i->si_addr - sp + (1 << 20) > 2 << 20) { signal(sig, SIG_DFL); return; }
    write_all(1, &out);
    const char *m = tr("error: demasiadas llamadas anidadas: se ha acabado la pila\n", "error: too many nested calls: stack overflow\n");
    if (write(2, m, strlen(m)) < 0) {}
    probe_dump();
    _exit(101);
}
#endif
static void guard_stack(void) {
#ifdef _WIN32
    ULONG n = 1 << 16;
    SetThreadStackGuarantee(&n);
#else
    // El aviso necesita una pila aparte: la normal ya no tiene sitio.
    stack_t s = {.ss_size = 1 << 16};
    s.ss_sp = malloc(s.ss_size);
    if (s.ss_sp) sigaltstack(&s, 0);
#endif
}

void rt_init(int argc, char **argv) {
    guard_stack();
#ifdef _WIN32
    AddVectoredExceptionHandler(1, on_fault);
#else
    struct sigaction a = {.sa_flags = SA_SIGINFO | SA_ONSTACK};
    a.sa_sigaction = on_fault;
    sigaction(SIGSEGV, &a, 0);
    sigaction(SIGBUS, &a, 0);
    // La pila crece sola hasta este límite: el normal, 8 MB, se queda corto.
    struct rlimit r;
    rlim_t want = (rlim_t)256 << 20;
    if (!getrlimit(RLIMIT_STACK, &r) && r.rlim_cur < want) {
        r.rlim_cur = r.rlim_max < want ? r.rlim_max : want;
        setrlimit(RLIMIT_STACK, &r);
    }
#endif
    argc_ = argc;
    argv_ = argv;
    const char *l = getenv("FRAGUA_LANG");
#ifdef _WIN32
    spanish = PRIMARYLANGID(GetUserDefaultUILanguage()) == LANG_SPANISH;
    _setmode(0, _O_BINARY);
    _setmode(1, _O_BINARY);
    SetConsoleOutputCP(CP_UTF8);
    SetConsoleCP(CP_UTF8);
    split_args(GetCommandLineW());
#else
    if (!l) l = getenv("LANG");
#endif
    if (l) spanish = !strncmp(l, "es", 2);
    out_tty = isatty(1);
}
void rt_end(void) {
    end_lines();
    rt_out_all();
    if (out.cap) rt_free(out.ptr, out.cap);
    if (err.cap) rt_free(err.ptr, err.cap);
    out = err = (Str){0};
    leaks();
}
void rt_exit(i64 c) { only_me(); rt_out_all(); exit((int)c); }

// ---- valores inventados ----
// Un caso puede no acabar nunca (o casi): pasado un tiempo, se cuenta lo que haya.
#define PROBE_MS (probe.replay ? 400 : 1200)
#ifdef _WIN32
static DWORD WINAPI probe_clock(void *p) {
    Sleep(PROBE_MS);
#else
static void probe_clock(int p) {
#endif
    char b[80];
    int n = snprintf(b, sizeof b, "\n\1k %lld\n\1s %lld\n", (long long)probe.seen, (long long)probe.ready);
    (void)p;
    if (write(2, b, n) < 0) {}
#ifdef _WIN32
    TerminateProcess(GetCurrentProcess(), 0);
    return 0;
#else
    _exit(0);
#endif
}
static uint64_t probe_next(void) {
    uint64_t z = probe.seed += 0x9E3779B97F4A7C15u;
    z = (z ^ z >> 30) * 0xBF58476D1CE4E5B9u;
    z = (z ^ z >> 27) * 0x94D049BB133111EBu;
    return z ^ z >> 31;
}
static void probe_keep(i64 v) {
    if (probe.n == probe.cap) {
        probe.cap = probe.cap ? probe.cap * 2 : 64;
        probe.v = realloc(probe.v, probe.cap * sizeof *probe.v);
        if (!probe.v) oom();
    }
    probe.v[probe.n++] = v;
}
// Con un archivo de casos (uno por línea) se repiten esos; si empieza por «=», enseñándolos.
// Con valores inventados se puede pedir memoria sin fin: a partir de aquí, 2 GB como mucho.
void rt_limit(void) {
    limited = 1;
#ifdef _WIN32
    HANDLE j = CreateJobObjectW(0, 0);
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION l = {0};
    l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    l.ProcessMemoryLimit = (size_t)2 << 30;
    if (j && SetInformationJobObject(j, JobObjectExtendedLimitInformation, &l, sizeof l)) AssignProcessToJobObject(j, GetCurrentProcess());
#else
    struct rlimit l = {(rlim_t)2 << 30, (rlim_t)2 << 30};
    setrlimit(RLIMIT_DATA, &l);
#endif
}
i64 rt_replay(void) { return probe.replay == 2; }
void rt_ready(void) { probe.ready++; probe.inside = 1; }
// No ha salido ningún valor que cumpla lo que pide su tipo: este caso no vale.
void rt_void(void) { probe.none = 1; probe.voids++; }
i64 rt_voided(void) { return probe.none; }
// Un intento que no vale se olvida, para que reducir un fallo solo toque lo que de verdad se usó. Al
// repetir un caso no hay más intentos: 1.
i64 rt_mark(void) { return probe.n; }
i64 rt_back(i64 at) {
    if (probe.replay) return 1;
    probe.n = at;
    return 0;
}
i64 rt_case(void) {
    probe.inside = probe.none = 0;
    if (!probe.on) {
        probe.on = 1;
        // «+n»: sigue a partir del caso n.
        if (argc_ > 2 && argv_[2][0] == '+') probe.seen = atoll(argv_[2] + 1);
        FILE *f = argc_ > 2 && argv_[2][0] != '+' ? open_((const uint8_t *)argv_[2], strlen(argv_[2]), "rb") : 0;
        if (f) {
            fseek(f, 0, SEEK_END);
            long n = ftell(f);
            rewind(f);
            probe.next = malloc(n + 1);
            if (!probe.next) oom();
            probe.next[fread(probe.next, 1, n, f)] = 0;
            fclose(f);
            probe.replay = 1;
            if (*probe.next == '=') { probe.replay = 2; probe.next++; }
        }
#ifdef _WIN32
        CloseHandle(CreateThread(0, 1 << 16, probe_clock, 0, 0, 0));
#else
        signal(SIGALRM, probe_clock);
        struct itimerval t = {.it_value = {PROBE_MS / 1000, PROBE_MS % 1000 * 1000}};
        setitimer(ITIMER_REAL, &t, 0);
#endif
    }
    if (probe.replay ? !*probe.next : probe.ready >= 2000 || probe.seen >= 50000 || (probe.voids >= 300 && probe.ready < probe.voids)) {
        fprintf(stderr, "\1o %lld\n", (long long)probe.ready);
        free(probe.v);
        probe.on = 0;
        return 0;
    }
    // Cada caso depende solo de su número: siempre salen los mismos.
    probe.seed = (uint64_t)++probe.seen << 32;
    probe.at = probe.n = 0;
    if (probe.replay) {
        while (*probe.next && *probe.next != '\n') {
            probe_keep(strtoll(probe.next, &probe.next, 10));
            while (*probe.next == ' ') probe.next++;
        }
        if (*probe.next) probe.next++;
    }
    return 1;
}
// Un número entre lo y hi: a menudo pequeño, a veces en el borde, donde están los fallos.
i64 rt_draw(i64 lo, i64 hi) {
    i64 v = 0;
    if (probe.replay) {
        if (probe.at < probe.n) v = probe.v[probe.at++];
    } else {
        // Los primeros casos, pequeños: así no se queda atascado en un bucle enorme.
        uint64_t r = probe_next(), k = probe.seen <= 200 ? 0 : r & 15;
        r >>= 4;
        if (k < 8) v = (i64)(r % 21) - 6;
        else if (k == 8) v = lo;
        else if (k == 9) v = hi;
        else if (k == 10) v = r & 1 ? lo + (hi > lo) : hi - (hi > lo);
        else {
            // Cualquier tamaño es igual de probable.
            v = (i64)(probe_next() >> (1 + r % 63));
            if (r >> 32 & 1) v = -v;
        }
        if (v < lo || v > hi) v = (i64)((uint64_t)lo + ((uint64_t)hi - (uint64_t)lo == UINT64_MAX ? r : r % ((uint64_t)hi - (uint64_t)lo + 1)));
        probe_keep(v);
    }
    return v < lo ? lo : v > hi ? hi : v;
}
// ¿Otro elemento más en la lista?
i64 rt_more(void) {
    if (probe.replay) return probe.at < probe.n && probe.v[probe.at++] != 0;
    i64 v = probe_next() % 8 != 0;
    probe_keep(v);
    return v;
}
i64 rt_test_index(void) { return argc_ > 1 ? atoll(argv_[1]) : -1; }
i64 rt_argc(void) { return argc_; }
void rt_arg(i64 i, Str *s) { put(s, argv_[i], strlen(argv_[i])); }
i64 rt_spanish(void) { return spanish; }

i64 rt_read_file(const uint8_t *p, i64 n, Str *s) {
    FILE *f = open_(p, n, "rb");
    if (!f) return errno ? errno : EIO;
    if (!fseek(f, 0, SEEK_END)) {
        i64 z = ftell(f);
        rewind(f);
        if (z > 0 && s->cap - s->len < z) { s->ptr = rt_realloc(s->ptr, s->cap, s->len + z); s->cap = s->len + z; }
    }
    for (;;) {
        if (s->cap == s->len) { char c; size_t k = fread(&c, 1, 1, f); if (!k) break; put(s, &c, 1); }
        size_t k = fread(s->ptr + s->len, 1, s->cap - s->len, f);
        if (!k && s->cap != s->len) break;
        s->len += k;
    }
    int e = ferror(f) ? EIO : 0;
    fclose(f);
    return e;
}
i64 rt_write_file(const uint8_t *p, i64 n, const uint8_t *d, i64 m, i64 append) {
    FILE *f = open_(p, n, append ? "ab" : "wb");
    if (!f) return errno ? errno : EIO;
    int e = fwrite(d, 1, m, f) != (size_t)m ? EIO : 0;
    if (fclose(f) && !e) e = EIO;
    return e;
}
// Borra un archivo, nunca una carpeta.
i64 rt_remove_file(const uint8_t *p, i64 n) {
#ifdef _WIN32
    wchar_t *w = wide(p, n);
    int r = _wunlink(w);
    int e = errno;
    free(w);
#else
    char *b = cstr(p, n);
    int r = unlink(b);
    int e = errno;
    free(b);
#endif
    return r ? (e ? e : EIO) : 0;
}
i64 rt_make_dir(const uint8_t *p, i64 n) {
#ifdef _WIN32
    wchar_t *w = wide(p, n);
    int r = _wmkdir(w);
    int e = errno;
    free(w);
#else
    char *b = cstr(p, n);
    int r = mkdir(b, 0777);
    int e = errno;
    free(b);
#endif
    return r ? (e ? e : EIO) : 0;
}
void rt_errmsg(i64 c, Str *s) {
    const char *m = c == ENOENT ? tr("no existe", "not found")
                  : c == EACCES ? tr("sin permiso, o es una carpeta", "permission denied, or it is a folder")
                  : c == EEXIST ? tr("ya existe", "already exists")
                  : c == EIO ? tr("fallo al leer o escribir", "read or write failure") : strerror((int)c);
    put(s, m, strlen(m));
}
// 0: no existe, 1: archivo, 2: carpeta
i64 rt_kind(const uint8_t *p, i64 n) {
#ifdef _WIN32
    wchar_t *w = wide(p, n);
    DWORD a = GetFileAttributesW(w);
    free(w);
    return a == INVALID_FILE_ATTRIBUTES ? 0 : a & FILE_ATTRIBUTE_DIRECTORY ? 2 : 1;
#else
    struct stat st;
    char *b = cstr(p, n);
    int r = stat(b, &st);
    free(b);
    return r ? 0 : S_ISDIR(st.st_mode) ? 2 : 1;
#endif
}
// Nombres separados por '\0'.
i64 rt_list_dir(const uint8_t *p, i64 n, Str *s) {
#ifdef _WIN32
    Str q = {0};
    put(&q, p, n);
    put(&q, "\\*", 2);
    wchar_t *w = wide(q.ptr, q.len);
    rt_free(q.ptr, q.cap);
    WIN32_FIND_DATAW d;
    HANDLE h = FindFirstFileW(w, &d);
    free(w);
    if (h == INVALID_HANDLE_VALUE) return ENOENT;
    do {
        if (!wcscmp(d.cFileName, L".") || !wcscmp(d.cFileName, L"..")) continue;
        narrow(s, d.cFileName);
        put(s, "", 1);
    } while (FindNextFileW(h, &d));
    FindClose(h);
#else
    char *b = cstr(p, n);
    DIR *h = opendir(b);
    free(b);
    if (!h) return errno;
    for (struct dirent *d; (d = readdir(h));) {
        if (!strcmp(d->d_name, ".") || !strcmp(d->d_name, "..")) continue;
        put(s, d->d_name, strlen(d->d_name) + 1);
    }
    closedir(h);
#endif
    return 0;
}
i64 rt_read_line(Str *s) {
    int c, any = 0;
    rt_out_all();
    while ((c = getc(stdin)) != EOF) {
        any = 1;
        if (c == '\n') break;
        char b = c;
        put(s, &b, 1);
    }
    if (s->len && s->ptr[s->len - 1] == '\r') s->len--;
    return any;
}
i64 rt_env(const uint8_t *p, i64 n, Str *s) {
#ifdef _WIN32
    wchar_t *w = wide(p, n), *v = _wgetenv(w);
    free(w);
    if (!v) return 0;
    narrow(s, v);
#else
    char *b = cstr(p, n), *v = getenv(b);
    free(b);
    if (!v) return 0;
    put(s, v, strlen(v));
#endif
    return 1;
}
i64 rt_unix_ms(void) {
    struct timespec t;
    timespec_get(&t, TIME_UTC);
    return (i64)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
i64 rt_ticks(void) {
#ifdef _WIN32
    LARGE_INTEGER c, f;
    QueryPerformanceCounter(&c);
    QueryPerformanceFrequency(&f);
    return (i64)((__int128)c.QuadPart * 1000000000 / f.QuadPart);
#else
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (i64)t.tv_sec * 1000000000 + t.tv_nsec;
#endif
}
