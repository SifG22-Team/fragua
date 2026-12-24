// Lo que std/net.fra necesita del sistema: conexiones y HTTPS. Lo que llega de fuera se lee en Fragua.
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <winhttp.h>
#else
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <sys/socket.h>
#include <unistd.h>
#endif
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef int64_t i64;
// El último error de este hilo, en los dos idiomas: Fragua elige.
static _Thread_local char es_[256], en_[256];
static i64 bad(const char *es, const char *en) { snprintf(es_, 256, "%s", es); snprintf(en_, 256, "%s", en); return 0; }
static i64 badn(const char *es, const char *en, i64 code) {
    snprintf(es_, 256, "%s (%lld)", es, (long long)code);
    snprintf(en_, 256, "%s (%lld)", en, (long long)code);
    return 0;
}
const char *fi_error(i64 spanish) { return spanish ? es_ : en_; }

static void *need(void *p) {
    if (!p) { fputs("error: no queda memoria / out of memory\n", stderr); exit(101); }
    return p;
}

// ---- una respuesta de otro servidor ----
typedef struct { i64 status, headn, bodyn, headc, bodyc, max; char *head; uint8_t *body; int big; } Got;

static int grow(void **p, i64 *cap, i64 want) {
    if (want <= *cap) return 1;
    i64 c = want + want / 2 + 1024;
    void *q = realloc(*p, (size_t)c);
    if (!q) return 0;
    *p = q; *cap = c;
    return 1;
}
static int more(Got *g, const void *p, i64 n) {
    if (n <= 0) return 1;
    if (n > g->max - g->bodyn) { g->big = 1; return 0; }
    if (!grow((void **)&g->body, &g->bodyc, g->bodyn + n)) { g->big = 1; return 0; }
    memcpy(g->body + g->bodyn, p, (size_t)n);
    g->bodyn += n;
    return 1;
}
void fi_free(i64 id) {
    Got *g = (Got *)(intptr_t)id;
    if (!g) return;
    free(g->head); free(g->body); free(g);
}
i64 fi_got(i64 id, i64 what) {
    Got *g = (Got *)(intptr_t)id;
    return what == 0 ? g->status : what == 1 ? g->headn : g->bodyn;
}
void fi_copy(i64 id, i64 what, uint8_t *out, i64 n) {
    Got *g = (Got *)(intptr_t)id;
    i64 have = what == 1 ? g->headn : g->bodyn;
    if (n > have) n = have;
    if (n > 0) memcpy(out, what == 1 ? (void *)g->head : (void *)g->body, (size_t)n);
}
static i64 too_big(void) { return bad("la respuesta es demasiado grande", "the reply is too big"); }

// Un trozo de `p`, hasta `stop` o el final, como texto de C. Lo deja apuntando a lo que sigue.
static char *piece(const uint8_t **p, i64 *n, int stop) {
    const uint8_t *e = stop && *n > 0 ? memchr(*p, stop, (size_t)*n) : 0;
    i64 k = e ? e - *p : *n;
    char *r = need(malloc((size_t)k + 1));
    if (k > 0) memcpy(r, *p, (size_t)k);
    r[k] = 0;
    if (*n > 0) *p += e ? k + 1 : k;
    *n -= e ? k + 1 : k;
    return r;
}
static i64 http(const char *, const char *, const char *, const uint8_t *, i64, i64, i64);
// `what`: el método, la dirección y las cabeceras, en ese orden y con un salto de línea entre ellos.
i64 fi_http(const uint8_t *what, i64 size, const uint8_t *body, i64 n, i64 ms, i64 max) {
    char *m = piece(&what, &size, '\n'), *u = piece(&what, &size, '\n'), *h = piece(&what, &size, 0);
    i64 r = http(m, u, h, body, n, ms, max);
    free(m); free(u); free(h);
    return r;
}

#ifdef _WIN32
static wchar_t *wide(const char *s) {
    int n = MultiByteToWideChar(CP_UTF8, 0, s, -1, 0, 0);
    wchar_t *w = need(malloc(sizeof(wchar_t) * (size_t)(n > 0 ? n : 1)));
    w[0] = 0;
    if (n > 0) MultiByteToWideChar(CP_UTF8, 0, s, -1, w, n);
    return w;
}
// Una para todo el programa: así se aprovechan las conexiones ya abiertas.
static HINTERNET session(void) {
    static void *volatile one;
    HINTERNET h = InterlockedCompareExchangePointer(&one, 0, 0);
    if (h) return h;
    h = WinHttpOpen(0, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, 0, 0, 0);
    if (!h) h = WinHttpOpen(0, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, 0, 0, 0);
    if (!h) return 0;
    DWORD two = WINHTTP_PROTOCOL_FLAG_HTTP2;
    WinHttpSetOption(h, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, &two, sizeof two);
    HINTERNET old = InterlockedCompareExchangePointer(&one, h, 0);
    if (old) { WinHttpCloseHandle(h); return old; }
    return h;
}
static i64 http_error(DWORD e) {
    switch (e) {
    case ERROR_WINHTTP_NAME_NOT_RESOLVED: return bad("no encuentro ese servidor", "cannot find that server");
    case ERROR_WINHTTP_CANNOT_CONNECT: return bad("el servidor no contesta", "cannot connect to the server");
    case ERROR_WINHTTP_TIMEOUT: return bad("el servidor tarda demasiado", "the server takes too long");
    case ERROR_WINHTTP_CONNECTION_ERROR: return bad("se ha cortado la conexión", "the connection was lost");
    case ERROR_WINHTTP_INVALID_SERVER_RESPONSE: return bad("la respuesta no se entiende", "the reply makes no sense");
    case ERROR_WINHTTP_SECURE_FAILURE: return bad("no se puede comprobar que el servidor sea quien dice (certificado)", "cannot verify the server's identity (certificate)");
    case ERROR_WINHTTP_INVALID_URL: case ERROR_WINHTTP_UNRECOGNIZED_SCHEME: return bad("la dirección no es válida", "the address is not valid");
    default: return badn("fallo de red", "network error", e);
    }
}
static i64 http(const char *method, const char *url, const char *headers, const uint8_t *body, i64 n, i64 ms, i64 max) {
    if (n < 0 || n > 0x40000000) return bad("lo que envías es demasiado grande", "what you send is too big");
    HINTERNET s = session();
    if (!s) return http_error(GetLastError());
    wchar_t *u = wide(url), *m = wide(method), *h = wide(headers), *host = 0;
    Got *g = need(calloc(1, sizeof *g));
    g->max = max;
    HINTERNET c = 0, r = 0;
    int ok = 0;
    URL_COMPONENTS p = {.dwStructSize = sizeof p, .dwHostNameLength = -1, .dwUrlPathLength = -1, .dwExtraInfoLength = -1};
    if (!WinHttpCrackUrl(u, 0, 0, &p) || !p.dwHostNameLength) goto end;
    host = need(calloc(p.dwHostNameLength + 1, sizeof(wchar_t)));
    memcpy(host, p.lpszHostName, p.dwHostNameLength * sizeof(wchar_t));
    if (!(c = WinHttpConnect(s, host, p.nPort, 0))) goto end;
    // lpszUrlPath sigue hasta el final: lleva también lo que va detrás de «?».
    const wchar_t *path = p.dwUrlPathLength || p.dwExtraInfoLength ? (p.dwUrlPathLength ? p.lpszUrlPath : p.lpszExtraInfo) : L"/";
    DWORD flags = WINHTTP_FLAG_ESCAPE_DISABLE | (p.nScheme == INTERNET_SCHEME_HTTPS ? WINHTTP_FLAG_SECURE : 0);
    if (!(r = WinHttpOpenRequest(c, m, path, 0, 0, 0, flags))) goto end;
    // Ni galletas ni contraseñas de Windows por su cuenta; los saltos los da Fragua.
    DWORD off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION;
    if (!WinHttpSetOption(r, WINHTTP_OPTION_DISABLE_FEATURE, &off, sizeof off)) goto end;
    DWORD zip = WINHTTP_DECOMPRESSION_FLAG_ALL;
    WinHttpSetOption(r, WINHTTP_OPTION_DECOMPRESSION, &zip, sizeof zip);
    if (!WinHttpSetTimeouts(r, (int)ms, (int)ms, (int)ms, (int)ms)) goto end;
    if (h[0] && !WinHttpAddRequestHeaders(r, h, (DWORD)-1, WINHTTP_ADDREQ_FLAG_ADD)) goto end;
    if (!WinHttpSendRequest(r, 0, 0, n ? (void *)body : 0, (DWORD)n, (DWORD)n, 0) || !WinHttpReceiveResponse(r, 0)) goto end;
    DWORD code = 0, size = sizeof code;
    if (!WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, 0, &code, &size, 0)) goto end;
    g->status = code;
    size = 0;
    WinHttpQueryHeaders(r, WINHTTP_QUERY_RAW_HEADERS_CRLF, 0, 0, &size, 0);
    if (size) {
        wchar_t *w = need(calloc(1, size + sizeof(wchar_t)));
        if (WinHttpQueryHeaders(r, WINHTTP_QUERY_RAW_HEADERS_CRLF, 0, w, &size, 0)) {
            int k = WideCharToMultiByte(CP_UTF8, 0, w, -1, 0, 0, 0, 0);
            g->head = need(malloc((size_t)k + 1));
            WideCharToMultiByte(CP_UTF8, 0, w, -1, g->head, k, 0, 0);
            g->headn = k > 0 ? k - 1 : 0;
        }
        free(w);
    }
    uint8_t *buf = need(malloc(65536));
    for (;;) {
        DWORD got = 0;
        if (!WinHttpReadData(r, buf, 65536, &got)) break;
        if (!got) { ok = 1; break; }
        if (!more(g, buf, got)) break;
    }
    free(buf);
end:;
    DWORD e = GetLastError();
    if (r) WinHttpCloseHandle(r);
    if (c) WinHttpCloseHandle(c);
    free(u); free(m); free(h); free(host);
    if (ok) return (i64)(intptr_t)g;
    int big = g->big;
    fi_free((i64)(intptr_t)g);
    return big ? too_big() : http_error(e);
}
#else
// libcurl viene con casi todos los Linux. Se busca al usarla, así no hace falta para compilar.
typedef struct slist slist;
static struct {
    int ready;
    int (*global)(long);
    void *(*init)(void);
    void (*reset)(void *);
    int (*set)(void *, int, ...);
    int (*info)(void *, int, ...);
    int (*perform)(void *);
    slist *(*append)(slist *, const char *);
    void (*free_all)(slist *);
} C;
static void load(void) {
    const char *names[] = {"libcurl.so.4", "libcurl-gnutls.so.4", "libcurl.so"};
    void *l = 0;
    for (int i = 0; i < 3 && !l; i++) l = dlopen(names[i], RTLD_NOW | RTLD_LOCAL);
    if (!l) return;
    *(void **)&C.global = dlsym(l, "curl_global_init");
    *(void **)&C.init = dlsym(l, "curl_easy_init");
    *(void **)&C.reset = dlsym(l, "curl_easy_reset");
    *(void **)&C.set = dlsym(l, "curl_easy_setopt");
    *(void **)&C.info = dlsym(l, "curl_easy_getinfo");
    *(void **)&C.perform = dlsym(l, "curl_easy_perform");
    *(void **)&C.append = dlsym(l, "curl_slist_append");
    *(void **)&C.free_all = dlsym(l, "curl_slist_free_all");
    C.ready = C.global && C.init && C.reset && C.set && C.info && C.perform && C.append && C.free_all && C.global(3) == 0;
}
static size_t on_body(char *p, size_t a, size_t b, void *g) { return more(g, p, (i64)(a * b)) ? a * b : 0; }
static size_t on_head(char *p, size_t a, size_t b, void *v) {
    Got *g = v;
    i64 n = (i64)(a * b);
    if (n <= 0) return 0;
    // Puede haber varias («100 Continue»): vale la última.
    if (n > 5 && !memcmp(p, "HTTP/", 5)) g->headn = 0;
    if (g->headn + n > 1 << 20 || !grow((void **)&g->head, &g->headc, g->headn + n)) return 0;
    memcpy(g->head + g->headn, p, (size_t)n);
    g->headn += n;
    return (size_t)n;
}
static i64 http(const char *method, const char *url, const char *headers, const uint8_t *body, i64 n, i64 ms, i64 max) {
    static pthread_once_t once = PTHREAD_ONCE_INIT;
    static _Thread_local void *h;
    pthread_once(&once, load);
    if (!C.ready) return bad("falta la librería libcurl (paquete libcurl4 o libcurl)", "libcurl is missing (package libcurl4 or libcurl)");
    // La misma para cada hilo: así se aprovechan las conexiones ya abiertas.
    if (h) C.reset(h); else h = C.init();
    if (!h) return bad("no se ha podido preparar la conexión", "could not set up the connection");
    Got *g = need(calloc(1, sizeof *g));
    g->max = max;
    slist *l = C.append(0, "Expect:");
    char *all = need(strdup(headers));
    for (char *p = all, *q; *p; p = q) {
        q = strstr(p, "\r\n");
        if (q) { *q = 0; q += 2; } else q = p + strlen(p);
        slist *k = *p ? C.append(l, p) : l;
        if (k) l = k;
    }
    long secs = (long)((ms + 999) / 1000);
    int e = C.set(h, 10002, url)                                 // URL
        | C.set(h, 181, 3L)                                      // PROTOCOLS: http y https
        | C.set(h, 52, 0L) | C.set(h, 99, 1L)                    // FOLLOWLOCATION, NOSIGNAL
        | C.set(h, 156, (long)ms)                                // CONNECTTIMEOUT_MS
        | C.set(h, 19, 1L) | C.set(h, 20, secs)                  // LOW_SPEED: lo que puede estar callado
        | C.set(h, 20011, on_body) | C.set(h, 10001, (void *)g)  // WRITEFUNCTION, WRITEDATA
        | C.set(h, 20079, on_head) | C.set(h, 10029, (void *)g)  // HEADERFUNCTION, HEADERDATA
        | C.set(h, 10023, (void *)l);                            // HTTPHEADER
    C.set(h, 10102, "");                                         // ACCEPT_ENCODING: las que sepa
    if (!strcmp(method, "HEAD")) e |= C.set(h, 44, 1L);          // NOBODY
    else if (n || strcmp(method, "GET")) {
        if (n || !strcmp(method, "POST") || !strcmp(method, "PUT") || !strcmp(method, "PATCH"))
            e |= C.set(h, 47, 1L) | C.set(h, 30120, (i64)n) | C.set(h, 10015, n ? (const void *)body : (const void *)""); // POST, POSTFIELDSIZE_LARGE, POSTFIELDS
        e |= C.set(h, 10036, method);                            // CUSTOMREQUEST
    }
    if (!e) e = C.perform(h);
    long code = 0;
    C.info(h, 0x200002, &code);
    C.free_all(l);
    free(all);
    g->status = code;
    if (!e) return (i64)(intptr_t)g;
    int big = g->big;
    fi_free((i64)(intptr_t)g);
    if (big) return too_big();
    switch (e) {
    case 3: case 1: return bad("la dirección no es válida", "the address is not valid");
    case 6: return bad("no encuentro ese servidor", "cannot find that server");
    case 7: return bad("el servidor no contesta", "cannot connect to the server");
    case 28: return bad("el servidor tarda demasiado", "the server takes too long");
    case 18: case 52: case 56: return bad("se ha cortado la conexión", "the connection was lost");
    case 35: case 60: return bad("no se puede comprobar que el servidor sea quien dice (certificado)", "cannot verify the server's identity (certificate)");
    default: return badn("fallo de red", "network error", e);
    }
}
#endif

// ---- conexiones ----
#ifdef _WIN32
typedef SOCKET Sock;
#define NONE INVALID_SOCKET
#define closes closesocket
#define poll WSAPoll
#define MSG_NOSIGNAL 0
#define LAST WSAGetLastError()
#define LATER(e) ((e) == WSAEWOULDBLOCK || (e) == WSAEINTR)
#define E_USED WSAEADDRINUSE
#define E_DENIED WSAEACCES
static int start(void) {
    static volatile LONG done;
    WSADATA d;
    if (!done && !WSAStartup(MAKEWORD(2, 2), &d)) done = 1;
    return done;
}
static void later(Sock s) { u_long on = 1; ioctlsocket(s, FIONBIO, &on); }
static i64 now(void) { return (i64)GetTickCount64(); }
#else
typedef int Sock;
#define NONE (-1)
#define closes close
#define LAST errno
#define LATER(e) ((e) == EAGAIN || (e) == EWOULDBLOCK || (e) == EINTR)
#define E_USED EADDRINUSE
#define E_DENIED EACCES
static int start(void) { return 1; }
static void later(Sock s) { fcntl(s, F_SETFL, fcntl(s, F_GETFL, 0) | O_NONBLOCK); fcntl(s, F_SETFD, FD_CLOEXEC); }
#include <time.h>
static i64 now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (i64)t.tv_sec * 1000 + t.tv_nsec / 1000000; }
#endif

typedef struct {
    Sock s, s2;      // s2: el otro extremo de «este ordenador» (IPv6), solo al escuchar
    int refs, busy;  // busy: hay una petición sin contestar
    int shut, sent, dead;
    uint8_t *out;    // lo que aún no ha cabido
    i64 outn, outo, outc;
} Conn;
#define CONN(id) ((Conn *)(intptr_t)(id))

static Conn *conn(Sock s) {
    Conn *c = need(calloc(1, sizeof *c));
    c->s = s; c->s2 = NONE; c->refs = 1;
    int on = 1;
    setsockopt(s, IPPROTO_TCP, TCP_NODELAY, (void *)&on, sizeof on);
    later(s);
    return c;
}
static Sock listens(int family, const void *a, int n, int v6only) {
    Sock s = socket(family, SOCK_STREAM, IPPROTO_TCP);
    if (s == NONE) return NONE;
    int on = 1;
#ifdef _WIN32
    setsockopt(s, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (void *)&on, sizeof on);
#else
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, (void *)&on, sizeof on);
#endif
    if (family == AF_INET6) setsockopt(s, IPPROTO_IPV6, IPV6_V6ONLY, (void *)&v6only, sizeof v6only);
    if (bind(s, a, n) || listen(s, 512)) { int e = LAST; closes(s);
#ifdef _WIN32
        WSASetLastError(e);
#else
        errno = e;
#endif
        return NONE; }
    return s;
}
static int port_of(Sock s) {
    struct sockaddr_storage a;
    socklen_t n = sizeof a;
    if (getsockname(s, (void *)&a, &n)) return 0;
    return ntohs(a.ss_family == AF_INET6 ? ((struct sockaddr_in6 *)&a)->sin6_port : ((struct sockaddr_in *)&a)->sin_port);
}
i64 fi_listen(i64 port, i64 everyone) {
    if (!start()) return bad("no hay red", "there is no network");
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons((uint16_t)port)};
    struct sockaddr_in6 b = {.sin6_family = AF_INET6, .sin6_port = htons((uint16_t)port)};
    Sock s = NONE, t = NONE;
    if (everyone) {
        s = listens(AF_INET6, &b, sizeof b, 0);
        if (s == NONE && LAST != E_USED) { a.sin_addr.s_addr = htonl(INADDR_ANY); s = listens(AF_INET, &a, sizeof a, 0); }
    } else {
        a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        s = listens(AF_INET, &a, sizeof a, 0);
        if (s != NONE) {
            b.sin6_addr = in6addr_loopback;
            b.sin6_port = htons((uint16_t)port_of(s));
            t = listens(AF_INET6, &b, sizeof b, 1);
        }
    }
    if (s == NONE) {
        int e = LAST;
        if (e == E_USED) return badn("ese puerto ya lo está usando otro programa", "another program is already using that port", port);
        if (e == E_DENIED) return badn("el sistema no deja usar ese puerto", "the system does not allow that port", port);
        return badn("no se puede escuchar en ese puerto", "cannot listen on that port", e);
    }
    Conn *c = conn(s);
    if ((c->s2 = t) != NONE) later(t);
    return (i64)(intptr_t)c;
}
i64 fi_port(i64 id) { return port_of(CONN(id)->s); }
i64 fi_accept(i64 id) {
    Conn *c = CONN(id);
    for (int i = 0; i < 2; i++) {
        Sock l = i ? c->s2 : c->s;
        if (l == NONE) continue;
        Sock s = accept(l, 0, 0);
        if (s != NONE) return (i64)(intptr_t)conn(s);
    }
    return 0;
}

static void flush(Conn *c) {
    while (!c->dead && c->outo < c->outn) {
        i64 k = c->outn - c->outo;
        int n = (int)send(c->s, (void *)(c->out + c->outo), k > 1 << 20 ? 1 << 20 : (int)k, MSG_NOSIGNAL);
        if (n > 0) c->outo += n;
        else if (n < 0 && LATER(LAST)) return;
        else c->dead = 1;
    }
    c->outn = c->outo = 0;
    if (c->outc > 65536) { free(c->out); c->out = 0; c->outc = 0; }
    if (c->shut && !c->sent) { c->sent = 1; shutdown(c->s, 1); }
}
static void put(Conn *c, const uint8_t *p, i64 n) {
    if (n <= 0 || c->dead) return;
    if (!grow((void **)&c->out, &c->outc, c->outn + n)) { c->dead = 1; return; }
    memcpy(c->out + c->outn, p, (size_t)n);
    c->outn += n;
}
// Envía sin esperar: lo que no quepa sale cuando el otro lea (fi_wait).
void fi_answer(i64 id, const uint8_t *head, i64 n, const uint8_t *body, i64 m, i64 keep) {
    Conn *c = CONN(id);
    c->busy = 0;
    if (!keep) c->shut = 1;
    put(c, head, n);
    put(c, body, m);
    flush(c);
}
// Un aviso a mitad de petición («100 Continue»).
void fi_note(i64 id, const uint8_t *p, i64 n) { put(CONN(id), p, n); flush(CONN(id)); }

void fi_take(i64 id) { CONN(id)->busy = 1; CONN(id)->refs++; }
void fi_drop(i64 id) {
    Conn *c = CONN(id);
    if (!c || --c->refs) return;
    // El programa acaba con algo a medio enviar: se le dan unos segundos.
    for (i64 end = now() + 5000; !c->dead && c->outo < c->outn && now() < end;) {
        struct pollfd f = {.fd = c->s, .events = POLLOUT};
        if (poll(&f, 1, 100) > 0) flush(c);
    }
    closes(c->s);
    if (c->s2 != NONE) closes(c->s2);
    free(c->out);
    free(c);
}
// 0: sin contestar; 1: queda algo por salir; 2: rota; 3: se está cerrando.
i64 fi_state(i64 id, i64 what) {
    Conn *c = CONN(id);
    return what == 0 ? c->busy : what == 1 ? c->outo < c->outn : what == 2 ? c->dead : c->shut;
}
// Espera a que pase algo. `ready`: 1 si tiene algo que leer, 2 si ha salido algo de lo que quedaba.
i64 fi_wait(i64 id, const i64 *l, i64 n, uint8_t *ready, i64 ms) {
    Conn *c = CONN(id);
    struct pollfd *f = need(malloc(sizeof *f * (size_t)(n + 2)));
    i64 *who = need(malloc(sizeof *who * (size_t)(n + 2)));
    int k = 0;
    f[k] = (struct pollfd){.fd = c->s, .events = POLLIN}; who[k++] = -1;
    if (c->s2 != NONE) { f[k] = (struct pollfd){.fd = c->s2, .events = POLLIN}; who[k++] = -1; }
    for (i64 i = 0; i < n; i++) {
        Conn *x = CONN(l[i]);
        ready[i] = 0;
        if (x->dead) { ready[i] = 1; ms = 0; continue; }
        if (x->busy) continue;
        // Mientras no lea lo que se le ha enviado, no se le escucha.
        f[k] = (struct pollfd){.fd = x->s, .events = x->outo < x->outn ? POLLOUT : POLLIN}; who[k++] = i;
    }
    int r = poll(f, k, (int)ms);
    i64 come = 0;
    for (int i = 0; r > 0 && i < k; i++) {
        if (!f[i].revents) continue;
        if (who[i] < 0) { come = 1; continue; }
        Conn *x = CONN(l[who[i]]);
        if (f[i].events == POLLOUT) { flush(x); ready[who[i]] = 2; }
        else ready[who[i]] = 1;
    }
    free(f); free(who);
    return come;
}
// Cuánto ha leído; 0 si aún no hay nada; -1 si se ha acabado.
i64 fi_read(i64 id, uint8_t *p, i64 n, i64 ms) {
    Conn *c = CONN(id);
    if (c->dead) return -1;
    for (int i = 0;; i++) {
        int r = (int)recv(c->s, (void *)p, n > 1 << 20 ? 1 << 20 : (int)n, 0);
        if (r > 0) return r;
        if (r == 0 || !LATER(LAST)) { c->dead = 1; return -1; }
        if (!ms || i) return 0;
        struct pollfd f = {.fd = c->s, .events = POLLIN};
        poll(&f, 1, (int)ms);
    }
}
// Envía y espera a que salga todo. 0 si no ha podido.
i64 fi_write(i64 id, const uint8_t *p, i64 n, i64 ms) {
    Conn *c = CONN(id);
    for (i64 i = 0; i < n && !c->dead;) {
        i64 k = n - i;
        int r = (int)send(c->s, (void *)(p + i), k > 1 << 20 ? 1 << 20 : (int)k, MSG_NOSIGNAL);
        if (r > 0) { i += r; continue; }
        if (!LATER(LAST)) { c->dead = 1; break; }
        struct pollfd f = {.fd = c->s, .events = POLLOUT};
        if (poll(&f, 1, (int)ms) <= 0) return bad("el otro lado tarda demasiado", "the other side takes too long");
    }
    return c->dead ? bad("se ha cortado la conexión", "the connection was lost") : 1;
}
i64 fi_connect(const uint8_t *name, i64 size, i64 port, i64 ms) {
    if (!start()) return bad("no hay red", "there is no network");
    struct addrinfo hint = {.ai_socktype = SOCK_STREAM}, *all = 0;
    char p[16];
    snprintf(p, sizeof p, "%d", (int)port);
    char *host = piece(&name, &size, 0);
    int e0 = getaddrinfo(host, p, &hint, &all);
    free(host);
    if (e0 || !all) return bad("no encuentro ese servidor", "cannot find that server");
    i64 end = now() + ms;
    int slow = 0;
    for (struct addrinfo *a = all; a; a = a->ai_next) {
        Sock s = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (s == NONE) continue;
        later(s);
        int ok = !connect(s, a->ai_addr, (int)a->ai_addrlen);
        i64 left = end - now();
        if (!ok && left > 0) {
            int e = 0;
            socklen_t n = sizeof e;
#ifdef _WIN32
            fd_set w, x;
            FD_ZERO(&w); FD_ZERO(&x); FD_SET(s, &w); FD_SET(s, &x);
            struct timeval t = {(long)(left / 1000), (long)(left % 1000 * 1000)};
            int r = select(0, 0, &w, &x, &t);
#else
            struct pollfd f = {.fd = s, .events = POLLOUT};
            int r = poll(&f, 1, (int)left);
#endif
            slow |= r == 0;
            ok = r > 0 && !getsockopt(s, SOL_SOCKET, SO_ERROR, (void *)&e, &n) && !e;
        }
        if (ok) { freeaddrinfo(all); return (i64)(intptr_t)conn(s); }
        closes(s);
    }
    freeaddrinfo(all);
    return slow ? bad("el servidor tarda demasiado", "the server takes too long") : bad("el servidor no contesta", "cannot connect to the server");
}
