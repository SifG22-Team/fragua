// Funciones de C para probar que Fragua sabe llamarlas (ver ../c.fra).
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef struct { uint8_t a; int64_t b; int16_t c; double d; int32_t e; } Mezcla;
typedef struct { int32_t x, y; } Punto;
typedef struct { Punto a, b; float t; } Tramo;

int64_t p_suma(int8_t a, uint8_t b, int16_t c, uint16_t d, int32_t e, uint32_t f, int64_t g, uint64_t h) { return a + b + c + d + e + (int64_t)f + g + (int64_t)h; }
int8_t p_bajo(int8_t a) { return (int8_t)(a - 1); }
uint8_t p_alto(uint8_t a) { return (uint8_t)(a + 1); }
double p_media(double a, float b, int32_t n) { return (a + b) / n; }
float p_mitad(float a) { return a / 2; }
_Bool p_par(int32_t n) { return n % 2 == 0; }
_Bool p_no(_Bool b) { return !b; }
int64_t p_largo(const char *t) { return (int64_t)strlen(t); }
int64_t p_muchos(int64_t a, double b, int64_t c, double d, int64_t e, double f, int64_t g, double h, int64_t i, double j, int64_t k, double l) {
    return a * 1 + c * 2 + e * 3 + g * 4 + i * 5 + k * 6 + (int64_t)(b * 7 + d * 8 + f * 9 + h * 10 + j * 11 + l * 12);
}
void p_dobla(int32_t *n) { *n *= 2; }
int64_t p_total(const int32_t *l, int64_t n) { int64_t t = 0; for (int64_t i = 0; i < n; i++) t += l[i]; return t; }
void p_cuenta(uint8_t *l, int64_t n) { for (int64_t i = 0; i < n; i++) l[i] = (uint8_t)(i * 3); }
void p_escribe(char *b, int32_t n, int32_t x) { snprintf(b, n, "x = %d", x); }
double p_mezcla(const Mezcla *m) { return m->a + m->b + m->c + m->d + m->e; }
void p_mueve(Tramo *t, int32_t d) { t->a.x += d; t->b.y -= d; t->t = 0.5f; }
int64_t p_puntos(const Punto *p, int64_t n) { int64_t t = 0; for (int64_t i = 0; i < n; i++) t += p[i].x * 10 + p[i].y; return t; }
const char *p_nombre(int32_t n) { return n == 0 ? 0 : n == 1 ? "uno" : n == 2 ? "ca\xF1\xF3n \xE2\x82\xAC" : ""; }
int32_t p_mala(int32_t n) { return -n; }
