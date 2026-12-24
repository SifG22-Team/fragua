// Ventanas de Fragua («use window»). Todo se dibuja en memoria y se enseña de una vez.
// Las medidas llegan en puntos: aquí se pasan a píxeles según la pantalla.
#include <stdint.h>
typedef int64_t i64;

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <windowsx.h>
#include <io.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    int used, open, shown, frames;
    HWND hwnd;
    HDC dc;
    HBITMAP bmp;
    uint32_t *px;
    int w, h;            // de lo dibujado, en píxeles
    int want_w, want_h;  // de la ventana
    double scale;
    // Lo que ha pasado desde el dibujo anterior.
    int mx, my, down, clicked, news, stop, again;
    uint32_t keys;
    wchar_t typed[32];
    int typed_n;
} Win;
static Win wins[16];
static FILE *script;  // En las pruebas: los clics y las teclas salen de un archivo.
static struct { int size, bold; HFONT f; } fonts[32];

static Win *get(i64 id) { return id >= 0 && id < 16 && wins[id].used ? &wins[id] : 0; }
static wchar_t *widen(const char *t) {
    int n = MultiByteToWideChar(CP_UTF8, 0, t, -1, 0, 0);
    wchar_t *w = malloc((n + 1) * sizeof *w);
    if (!w) exit(101);
    MultiByteToWideChar(CP_UTF8, 0, t, -1, w, n);
    w[n] = 0;
    return w;
}
static void resize(Win *w) {
    int nw = w->want_w > 0 ? w->want_w : 1, nh = w->want_h > 0 ? w->want_h : 1;
    if (w->px && nw == w->w && nh == w->h) return;
    BITMAPINFO b = {{sizeof(BITMAPINFOHEADER), nw, -nh, 1, 32, BI_RGB}};
    void *px = 0;
    HBITMAP bmp = CreateDIBSection(w->dc, &b, DIB_RGB_COLORS, &px, 0, 0);
    if (!bmp) return;
    SelectObject(w->dc, bmp);
    if (w->bmp) DeleteObject(w->bmp);
    w->bmp = bmp; w->px = px; w->w = nw; w->h = nh;
}
static int key_bit(WPARAM v) {
    static const int k[] = {VK_RETURN, VK_ESCAPE, VK_BACK, VK_DELETE, VK_TAB, VK_SPACE, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END};
    for (int i = 0; i < 12; i++) if (k[i] == (int)v) return i;
    return -1;
}
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM a, LPARAM b) {
    Win *w = (Win *)GetWindowLongPtrW(h, GWLP_USERDATA);
    if (!w) return DefWindowProcW(h, m, a, b);
    switch (m) {
    case WM_ERASEBKGND: return 1;
    case WM_PAINT: {
        PAINTSTRUCT p;
        HDC dc = BeginPaint(h, &p);
        BitBlt(dc, 0, 0, w->w, w->h, w->dc, 0, 0, SRCCOPY);
        EndPaint(h, &p);
        return 0;
    }
    case WM_SIZE:
        if (a != SIZE_MINIMIZED) { w->want_w = LOWORD(b); w->want_h = HIWORD(b); w->news = 1; }
        return 0;
    case WM_DPICHANGED: {
        RECT *r = (RECT *)b;
        w->scale = HIWORD(a) / 96.0;
        SetWindowPos(h, 0, r->left, r->top, r->right - r->left, r->bottom - r->top, SWP_NOZORDER | SWP_NOACTIVATE);
        w->news = 1;
        return 0;
    }
    case WM_MOUSEMOVE: w->mx = GET_X_LPARAM(b); w->my = GET_Y_LPARAM(b); w->news = 1; return 0;
    case WM_LBUTTONDOWN: SetCapture(h); w->mx = GET_X_LPARAM(b); w->my = GET_Y_LPARAM(b); w->down = 1; w->news = w->stop = 1; return 0;
    case WM_LBUTTONUP:
        w->mx = GET_X_LPARAM(b); w->my = GET_Y_LPARAM(b);
        w->clicked = w->down; w->down = 0; w->news = w->stop = 1;
        ReleaseCapture();
        return 0;
    case WM_CAPTURECHANGED: w->down = 0; w->news = 1; return 0;
    case WM_KEYDOWN: {
        int k = key_bit(a);
        if (k >= 0) { w->keys |= 1u << k; w->news = w->stop = 1; }
        return 0;
    }
    case WM_CHAR:
        if (a >= 32 && a != 127 && w->typed_n < 30) {
            w->typed[w->typed_n++] = (wchar_t)a;
            w->news = 1;
            // Las letras de fuera del plano básico llegan en dos mitades.
            if (a < 0xD800 || a >= 0xDC00) w->stop = 1;
        }
        return 0;
    case WM_CLOSE: w->open = 0; w->news = w->stop = 1; return 0;
    }
    return DefWindowProcW(h, m, a, b);
}

// Un programa sin consola no tiene dónde escribir un error: se enseña en un aviso al acabar.
static char errors[MAX_PATH];
static void show_errors(void) {
    fflush(stderr);
    FILE *f = fopen(errors, "rb");
    char b[2048];
    size_t n = f ? fread(b, 1, sizeof b - 1, f) : 0;
    if (f) fclose(f);
    b[n] = 0;
    if (n) { wchar_t *t = widen(b); MessageBoxW(0, t, L"Error", MB_ICONERROR | MB_SETFOREGROUND); free(t); }
    freopen("NUL", "w", stderr);
    DeleteFileA(errors);
}
static void catch_errors(void) {
    HANDLE h = GetStdHandle(STD_ERROR_HANDLE);
    char d[MAX_PATH];
    if ((h && h != INVALID_HANDLE_VALUE) || errors[0] || !GetTempPathA(sizeof d, d) || !GetTempFileNameA(d, "fra", 0, errors)) return;
    if (freopen(errors, "w", stderr)) { setvbuf(stderr, 0, _IONBF, 0); atexit(show_errors); }
}

i64 fw_open(const char *title, i64 width, i64 height) {
    static int once;
    int i = 0;
    while (i < 16 && wins[i].used) i++;
    if (i == 16) return -1;
    Win *w = &wins[i];
    memset(w, 0, sizeof *w);
    if (!once) {
        once = 1;
        const char *s = getenv("FRAGUA_WINDOW");
        if (s && *s) script = fopen(s, "rb");
        if (s && *s && !script) return -1;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if (!script) catch_errors();
        WNDCLASSEXW c = {sizeof c, CS_HREDRAW | CS_VREDRAW, proc, 0, 0, GetModuleHandleW(0), 0, LoadCursorW(0, (LPCWSTR)IDC_ARROW), 0, 0, L"FraguaWindow", 0};
        c.hIcon = LoadIconW(0, (LPCWSTR)IDI_APPLICATION);
        RegisterClassExW(&c);
    }
    w->dc = CreateCompatibleDC(0);
    SetBkMode(w->dc, TRANSPARENT);
    w->scale = script ? 1 : GetDpiForSystem() / 96.0;
    w->want_w = (int)(width * w->scale);
    w->want_h = (int)(height * w->scale);
    w->mx = w->my = -1;
    if (!script) {
        RECT r = {0, 0, w->want_w, w->want_h};
        DWORD style = WS_OVERLAPPEDWINDOW;
        AdjustWindowRectExForDpi(&r, style, 0, 0, (UINT)(w->scale * 96));
        wchar_t *t = widen(title);
        w->hwnd = CreateWindowExW(0, L"FraguaWindow", t, style, CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, 0, 0, GetModuleHandleW(0), 0);
        free(t);
        if (!w->hwnd) { DeleteDC(w->dc); return -1; }
        SetWindowLongPtrW(w->hwnd, GWLP_USERDATA, (LONG_PTR)w);
    }
    resize(w);
    w->used = w->open = 1;
    return i;
}

static void shot(Win *w, const char *path) {
    FILE *f = fopen(path, "wb");
    if (!f) return;
    int n = w->w * w->h * 4;
    BITMAPFILEHEADER a = {0x4D42, 54 + n, 0, 0, 54};
    BITMAPINFOHEADER b = {40, w->w, -w->h, 1, 32, BI_RGB};
    fwrite(&a, 14, 1, f); fwrite(&b, 40, 1, f); fwrite(w->px, 1, n, f);
    fclose(f);
}
// Una línea del guion. 0 si ya no quedan.
static int act(Win *w) {
    char l[512];
    while (fgets(l, sizeof l, script)) {
        l[strcspn(l, "\r\n")] = 0;
        int x = 0, y = 0;
        if (sscanf(l, "click %d %d", &x, &y) == 2) { w->mx = x; w->my = y; w->clicked = 1; w->down = 0; return 1; }
        if (sscanf(l, "hold %d %d", &x, &y) == 2) { w->mx = x; w->my = y; w->down = 1; return 1; }
        if (sscanf(l, "move %d %d", &x, &y) == 2) { w->mx = x; w->my = y; w->down = 0; return 1; }
        if (sscanf(l, "size %d %d", &x, &y) == 2) { w->want_w = x; w->want_h = y; return 1; }
        if (sscanf(l, "key %d", &x) == 1) { w->keys = 1u << (x & 31); return 1; }
        if (!strncmp(l, "type ", 5)) {
            wchar_t *t = widen(l + 5);
            for (w->typed_n = 0; t[w->typed_n] && w->typed_n < 30; w->typed_n++) w->typed[w->typed_n] = t[w->typed_n];
            free(t);
            return 1;
        }
        if (!strncmp(l, "shot ", 5)) shot(w, l + 5);
        if (!strcmp(l, "wait")) return 1;
    }
    return 0;
}

// Enseña lo dibujado y espera a que pase algo, como mucho `ms` (-1: lo que haga falta).
i64 fw_next(i64 id, i64 ms) {
    Win *w = get(id);
    if (!w || !w->open) return 0;
    GdiFlush();
    w->clicked = w->news = w->stop = 0;
    w->keys = 0;
    w->typed_n = 0;
    if (!w->frames++) return 1;
    if (script) {
        // Después de cada cosa se dibuja otra vez, para que se vea su efecto.
        if (w->again) { w->again = 0; return 1; }
        w->again = 1;
        w->open = act(w);
        resize(w);
        return w->open;
    }
    if (!w->shown) { w->shown = 1; ShowWindow(w->hwnd, SW_SHOWDEFAULT); }
    InvalidateRect(w->hwnd, 0, 0);
    UpdateWindow(w->hwnd);
    ULONGLONG end = GetTickCount64() + (ms > 0 ? ms : 0);
    for (;;) {
        MSG m;
        // Cada clic y cada tecla, en su propio dibujo: así no se pierde ninguno.
        while (!w->stop && PeekMessageW(&m, 0, 0, 0, PM_REMOVE)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if (w->news) { w->again = 1; break; }
        if (w->again) { w->again = 0; break; }
        ULONGLONG now = GetTickCount64();
        if (ms >= 0 && now >= end) break;
        MsgWaitForMultipleObjects(0, 0, 0, ms < 0 ? INFINITE : (DWORD)(end - now), QS_ALLINPUT);
    }
    if (!w->open) return 0;
    resize(w);
    return 1;
}
void fw_close(i64 id) {
    Win *w = get(id);
    if (!w) return;
    if (w->hwnd) { SetWindowLongPtrW(w->hwnd, GWLP_USERDATA, 0); DestroyWindow(w->hwnd); }
    DeleteDC(w->dc);
    if (w->bmp) DeleteObject(w->bmp);
    memset(w, 0, sizeof *w);
}
// 0 ancho, 1 alto, 2 ratón x, 3 ratón y, 4 clic, 5 apretado, 6 teclas
i64 fw_state(i64 id, i64 what) {
    Win *w = get(id);
    if (!w) return 0;
    switch (what) {
    case 0: return (i64)(w->w / w->scale);
    case 1: return (i64)(w->h / w->scale);
    case 2: return (i64)floor(w->mx / w->scale);
    case 3: return (i64)floor(w->my / w->scale);
    case 4: return w->clicked;
    case 5: return w->down;
    default: return w->keys;
    }
}
const char *fw_typed(i64 id) {
    static char b[128];
    Win *w = get(id);
    int n = w ? WideCharToMultiByte(CP_UTF8, 0, w->typed, w->typed_n, b, sizeof b - 1, 0, 0) : 0;
    b[n > 0 ? n : 0] = 0;
    return b;
}

// ---- dibujo ----
// Un color es 0xRRGGBB. El byte de arriba dice cuánto se transparenta: 0, nada; 0xFF, del todo.
static inline void blend(uint32_t *p, uint32_t c, double a) {
    uint32_t k = (uint32_t)(a * (255 - (c >> 24)) + 0.5);
    if (k >= 255) { *p = c & 0xFFFFFF; return; }
    uint32_t q = 255 - k, d = *p;
    uint32_t rb = ((c & 0xFF00FF) * k + (d & 0xFF00FF) * q + 0x800080) >> 8 & 0xFF00FF;
    uint32_t g = ((c & 0x00FF00) >> 8) * k + ((d & 0x00FF00) >> 8) * q + 0x80;
    *p = rb | (g & 0xFF00);
}
static double lim(double v, double lo, double hi) { return v < lo ? lo : v > hi ? hi : v; }
static int cut(double v, int hi) { return (int)lim(v, 0, hi); }

void fw_clear(i64 id, uint32_t c) {
    Win *w = get(id);
    if (!w) return;
    for (i64 i = 0; i < (i64)w->w * w->h; i++) blend(&w->px[i], c, 1);
}
// Rectángulo con las esquinas redondas; con `r` la mitad del lado, un círculo.
void fw_box(i64 id, double x, double y, double bw, double bh, double r, uint32_t c) {
    Win *w = get(id);
    if (!w || !(bw > 0) || !(bh > 0)) return;
    GdiFlush();
    double s = w->scale, hw = bw * s / 2, hh = bh * s / 2, cx = x * s + hw, cy = y * s + hh;
    r = lim(r * s, 0, hw < hh ? hw : hh);
    int x0 = cut(cx - hw - 1, w->w), x1 = cut(cx + hw + 2, w->w), y0 = cut(cy - hh - 1, w->h), y1 = cut(cy + hh + 2, w->h);
    for (int j = y0; j < y1; j++) {
        double dy = fabs(j + 0.5 - cy) - (hh - r);
        for (int i = x0; i < x1; i++) {
            double dx = fabs(i + 0.5 - cx) - (hw - r);
            double d = (dx > 0 && dy > 0 ? sqrt(dx * dx + dy * dy) : dx > dy ? dx : dy) - r;
            if (d < 0.5) blend(&w->px[(i64)j * w->w + i], c, d < -0.5 ? 1 : 0.5 - d);
        }
    }
}
void fw_line(i64 id, double ax, double ay, double bx, double by, double t, uint32_t c) {
    Win *w = get(id);
    if (!w) return;
    GdiFlush();
    double s = w->scale, r = t * s / 2, dx, dy, n;
    ax *= s; ay *= s; bx *= s; by *= s;
    dx = bx - ax; dy = by - ay; n = dx * dx + dy * dy;
    int x0 = cut(fmin(ax, bx) - r - 1, w->w), x1 = cut(fmax(ax, bx) + r + 2, w->w), y0 = cut(fmin(ay, by) - r - 1, w->h), y1 = cut(fmax(ay, by) + r + 2, w->h);
    for (int j = y0; j < y1; j++)
        for (int i = x0; i < x1; i++) {
            double px = i + 0.5 - ax, py = j + 0.5 - ay, k = n > 0 ? lim((px * dx + py * dy) / n, 0, 1) : 0;
            double d = hypot(px - k * dx, py - k * dy) - r;
            if (d < 0.5) blend(&w->px[(i64)j * w->w + i], c, d < -0.5 ? 1 : 0.5 - d);
        }
}
static void font(Win *w, double size, int bold) {
    int s = (int)(lim(size, 1, 1000) * w->scale + 0.5), i = 0;
    while (i < 32 && fonts[i].f && (fonts[i].size != s || fonts[i].bold != bold)) i++;
    if (i == 32) {
        SelectObject(w->dc, GetStockObject(SYSTEM_FONT));
        for (i = 0; i < 32; i++) { DeleteObject(fonts[i].f); fonts[i].f = 0; }
        i = 0;
    }
    if (!fonts[i].f) {
        fonts[i].size = s; fonts[i].bold = bold;
        fonts[i].f = CreateFontW(-s, 0, 0, 0, bold ? FW_SEMIBOLD : FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, L"Segoe UI");
    }
    SelectObject(w->dc, fonts[i].f);
}
void fw_text(i64 id, double x, double y, double size, int32_t bold, uint32_t c, const char *t) {
    Win *w = get(id);
    if (!w) return;
    font(w, size, bold);
    SetTextColor(w->dc, RGB(c >> 16 & 255, c >> 8 & 255, c & 255));
    wchar_t *u = widen(t);
    int n = (int)wcslen(u);
    TextOutW(w->dc, (int)lim(x * w->scale, -30000, 30000), (int)lim(y * w->scale, -30000, 30000), u, n > 8000 ? 8000 : n);
    free(u);
}
double fw_text_width(i64 id, double size, int32_t bold, const char *t) {
    Win *w = get(id);
    if (!w) return 0;
    font(w, size, bold);
    wchar_t *u = widen(t);
    SIZE z = {0, 0};
    GetTextExtentPoint32W(w->dc, u, (int)wcslen(u), &z);
    free(u);
    return z.cx / w->scale;
}
#else
// Falta hacerlo para Linux.
i64 fw_open(const char *t, i64 w, i64 h) { return -2; }
i64 fw_next(i64 id, i64 ms) { return 0; }
void fw_close(i64 id) {}
i64 fw_state(i64 id, i64 what) { return 0; }
const char *fw_typed(i64 id) { return ""; }
void fw_clear(i64 id, uint32_t c) {}
void fw_box(i64 id, double x, double y, double w, double h, double r, uint32_t c) {}
void fw_line(i64 id, double ax, double ay, double bx, double by, double t, uint32_t c) {}
void fw_text(i64 id, double x, double y, double size, int32_t bold, uint32_t c, const char *t) {}
double fw_text_width(i64 id, double size, int32_t bold, const char *t) { return 0; }
#endif
