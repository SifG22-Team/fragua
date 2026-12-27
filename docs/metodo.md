# Cómo demuestra Fragua

Este documento explica qué significa exactamente cada respuesta de `fragua prove`, cómo llega a ella, de qué
depende que sea cierta y cómo se miden las cifras que publicamos. El uso diario está en la [guía](guia.md).

## 1. Qué se demuestra

Fragua se ocupa de tres cosas distintas, con tres mecanismos distintos:

| | Cuándo | Qué ocurre si no lo consigue |
|:--|:--|:--|
| **Memoria.** Nadie usa memoria liberada, ni la libera dos veces, ni cambia un dato mientras otro lo mira | siempre, al compilar | el programa no compila |
| **Promesas.** Se cumple lo que dice cada `ensures` | con `fragua prove` | se comprueba al ejecutar |
| **Paradas.** Ningún desbordamiento, división entre cero, posición inexistente ni `panic` | con `fragua prove --all` | se comprueba al ejecutar |

La última columna es importante: **lo que no se demuestra no se ignora**. Se comprueba mientras el programa
funciona y, si falla, el programa se detiene con un mensaje en vez de seguir con un dato erróneo.

## 2. Qué significa cada respuesta

### Sobre las paradas (`--all`)

- **nada la para.** Para cualquier valor de los parámetros que cumpla sus `requires`, ni la función ni nada de lo
  que llama puede detener el programa. Hay dos formas de llegar aquí:
  - *Demostrado*, con el método del apartado 3.
  - *Ejecutada entera.* La función no tiene parámetros y no lee nada de fuera (archivos, reloj, teclado,
    argumentos). Siempre hace lo mismo, así que ejecutarla una vez entera cubre su único comportamiento
    posible. La salida lo indica, y aquí se cuenta aparte.
- **se para.** Hay un fallo y se enseñan los valores que lo provocan. No es una sospecha: la función se ha ejecutado
  con esos valores y se ha detenido.
- **podría pararse.** Ni lo demuestra ni encuentra un fallo. Enseña las líneas que quedan por cubrir.

Si una función usa C, la respuesta dice de qué funciones se fía: `(si C cumple: …)`.

### Sobre las promesas

- **demostrado.** Siempre que la función termine, el resultado cumple el `ensures`.
- **FALSO.** Hay un caso que lo incumple, y se enseña reducido.
- **sin cerrar.** Ninguna de las dos cosas. Dice cuántos casos ha probado sin encontrar un fallo.

En los contratos los números son los de las matemáticas, sin límite de tamaño. En el programa sí lo tienen: si una
cuenta no cabe, el programa se detiene antes de devolver un resultado falso, y `prove` lo avisa con un ejemplo.

## 3. Cómo se demuestra

**Letras en vez de números.** Fragua recorre la función sin darle valores concretos: cada parámetro es una letra. En
cada bifurcación sigue los dos caminos y recuerda qué condición se cumple en cada uno.

**Una obligación en cada sitio peligroso.** Al llegar a una división anota «el divisor no es cero»; al llegar a `l[i]`,
«`i` está entre 0 y la longitud»; en una suma, «el resultado cabe». Cada una es una *comprobación*, y son las que se
cuentan en las cifras.

**Reducción al absurdo.** Para demostrar una obligación supone lo contrario y busca una contradicción con todo lo que
sabe en ese punto. Lo hace un motor propio (`src/logic.rs`) que combina:

- polinomios con coeficientes exactos, sin redondeos;
- el método del símplex con fracciones exactas para las desigualdades, ajustadas a números enteros;
- productos de desigualdades conocidas, y que un cuadrado nunca es negativo;
- la separación en casos cuando hay un «o»: de cada contradicción aprende qué combinación era imposible, para no
  repetirla;
- las afirmaciones sobre todos los elementos de una lista, aplicadas a las posiciones que aparecen en la obligación.

Solo responde que sí cuando ha encontrado la contradicción. Si agota el esfuerzo permitido, o si un número intermedio
no cabe en 128 bits, responde que no lo sabe.

**Bucles.** Un bucle puede dar cualquier cantidad de vueltas, así que hace falta algo que se cumpla en todas: un
*invariante*. En otras herramientas suele escribirlo la persona. Fragua lo busca así:

1. Si una variable crece según un polinomio, calcula su fórmula exacta en la vuelta `k`.
2. Para el resto propone relaciones candidatas entre variables, longitudes, límites y las funciones que aparecen en la
   promesa.
3. Se queda con las que son ciertas al entrar y se conservan de una vuelta a la siguiente. Si cae alguna, vuelve a
   revisar las demás, hasta que no cae ninguna.

Lo que queda está demostrado por inducción sobre el número de vueltas.

**Listas.** Con las listas hace lo mismo, pero lo que propone habla de un tramo entero: «de aquí a aquí está ordenado»,
«todo lo de la izquierda es menor que esto», «esta parte es igual que la de antes». Los tramos van entre las posiciones que
se mueven en el bucle. Cuando se cambia un elemento, lo que se sabía sigue valiendo en las demás posiciones, y en esa hay que
volver a demostrarlo.

**Lo que un `struct` cumple siempre.** Su `requires` es una obligación al crearlo y tras cada cambio de un campo del que hable. A
cambio, se da por sabido al leer sus campos. Si cambian varios campos en líneas seguidas, la obligación va tras la última, y
hasta entonces no se da nada por sabido.

**Lo que descubre de un `struct`.** Si no lleva `requires`, Fragua lo busca:

1. Propone condiciones sobre sus campos: números entre sí, con las longitudes y con las cifras que el programa pone a su lado.
2. Las supone todas a la vez, e intenta demostrar cada una en cada sitio del programa que crea o cambia ese `struct`, también en
   los tests, en los `drop` y en cada versión de una función genérica.
3. Quita las que fallan en alguno y vuelve a empezar, porque quizá sostenían a otras. Cuando no cae ninguna, ha terminado.

Lo que queda es cierto por inducción: la primera vez que dejara de cumplirse tendría que ser en uno de esos sitios, y hasta
entonces todo lo supuesto era verdad. Vale para los valores que puede crear **ese programa**, y la respuesta lo dice: «con lo que
crea este programa». No se supone nada de un `struct` que cruza a C, que nadie crea o cuyas condiciones cuesta demasiado
comprobar. Ese límite se cuenta en trabajo y no en segundos, para que la respuesta no dependa del ordenador.

**Funciones que reciben otra.** `map`, `filter`, `fold` y `count` se siguen por dentro, con la función que les escribes en la
propia llamada, como si el bucle estuviera ahí. Solo si esa función no cambia nada de fuera.

**Llamadas y recursión.** De una función llamada se usa lo que promete. En una función recursiva, usar su propia promesa
en las llamadas internas equivale a una demostración por inducción, válida si la función termina. La definición de una
función solo se usa como igualdad matemática cuando antes se ha demostrado que siempre termina.

**Búsqueda de fallos.** Cuando algo no se cierra, Fragua escribe un programa que inventa miles de argumentos, lo ejecuta
y reduce el primer fallo al caso más pequeño que encuentra. Nunca ejecuta de esta forma una función que escriba en el
disco o llame a C.

### Un ejemplo completo

```fragua
fn fib(n: int) -> int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }

fn fast_fib(n: int) -> int
    requires n >= 0
    ensures result == fib(n)
{
    var a = 0
    var b = 1
    for _ in 0..n {
        let next = a + b
        a = b
        b = next
    }
    a
}

fn main() { assert(fast_fib(10) == 55) }
```

1. Demuestra que `fib` termina siempre, porque `n` baja en cada llamada. Ya puede usar su definición.
2. En el bucle, dos candidatas resisten: tras `k` vueltas, `a == fib(k)` y `b == fib(k + 1)`.
   - Al entrar, `a` vale 0 y `b` vale 1, que son `fib(0)` y `fib(1)`.
   - En una vuelta, la nueva `b` es `a + b`, es decir, `fib(k) + fib(k + 1)`, que por definición es `fib(k + 2)`.
3. Al salir ha dado `n` vueltas, así que `a == fib(n)`: la promesa queda demostrada para todo `n`.
4. Aparte, avisa de que con `n = 92` la suma ya no cabe en un entero de 64 bits. La promesa no se incumple: el programa se
   detiene.

## 4. De qué depende que sea cierto

Una demostración vale lo que valen las piezas en las que se apoya. En Fragua hay que confiar en:

- **el demostrador** (`prove.rs`, `logic.rs`) y el comprobador de memoria (`own.rs`);
- **el resto del compilador, LLVM y el procesador**;
- **el soporte en C** (`rt/`) y las partes internas de la biblioteca que manejan punteros;
- **las funciones de C** que declares, que deben hacer lo que dice su declaración.

Nada de eso está demostrado formalmente. Un error del demostrador podría hacer que diera por cierta una promesa falsa. No
puede, en cambio, romper la memoria: el acceso a cada posición se comprueba siempre al ejecutar, aunque esté demostrado. La
excepción es `--prove`, que quita las comprobaciones demostradas: con esa opción, la memoria depende también del demostrador.

De la biblioteca, el demostrador da por sabido lo que hacen sus funciones con las listas. Por ejemplo, que `sort` ordena: puede
demostrarlo de una función escrita en Fragua que ordene, pero la de la biblioteca usa punteros y no la ha demostrado.

Quedan **fuera** de lo que se demuestra:

- que un programa termine;
- quedarse sin memoria o sin pila (si encuentra un valor que agota la pila, lo avisa);
- que el programa haga lo que querías: solo se demuestra lo que está escrito en las promesas.

## 5. Qué no entiende todavía

Hay partes del lenguaje que el demostrador trata como desconocidas. No da una respuesta falsa: responde que no lo sabe.

- El valor de los decimales.
- El contenido de los textos y de los mapas; sí sus longitudes y si una clave está.
- Lo que hacen con una lista las funciones que cambian algo de fuera, como `l.each(|x| total += x)`.
- Lo que cumple siempre un `enum`, o un `struct` si no es una comparación sencilla entre sus campos.
- Que un contador no llega nunca al límite porque harían falta siglos: para él, podría llegar.

El último explica buena parte de las funciones que hoy quedan sin respuesta.

**Hay un límite que no depende de Fragua.** Desde Turing se sabe que ningún programa puede decidir, para todos los programas
posibles, si se detienen o fallan. Por eso «no lo sé» existirá siempre. La meta no es responder sobre todos los programas
imaginables, sino sobre los que se escriben de verdad.

## 6. Cómo se miden las cifras

**La meta.** `python bench/meta.py` pasa `fragua prove --all` por los 17 programas de `ejemplos/` y `bench/`, tal como están.
No tienen anotaciones puestas para ayudar. Los escribimos nosotros, así que indican cómo avanza Fragua, no cómo se comportará
con cualquier programa. Una prueba automática (`objetivo`, en `tests/suite.rs`) impide que las funciones con respuesta bajen de
una versión a otra. 

El tiempo de demostrar incluye buscar fallos en lo que no se cierra. En Windows ARM64, 19,4 segundos en
demostrar los 17 programas y 4,7 en compilarlos. Más de la mitad de ese tiempo se va en tres programas con funciones sin cerrar
(`fib`, `mandel` y `demostrar`). En cambio, `matrix` y `nbody`, demostrados enteros, tardan unos 0,03 segundos, frente a los 0,21 y
0,30 de compilarlos.

Los programas de `ejemplos/demostrado` y `bench/demostrado` no entran en estas cuentas, porque sí llevan escrito lo que piden.

**La velocidad.** `python bench/medir.py` compila cada programa en los tres lenguajes, comprueba que la salida sea idéntica,
los ejecuta por turnos y toma el mejor tiempo de cada uno. La media es geométrica, la habitual para comparar proporciones.
`python bench/demostrado/medir.py` hace lo mismo para ver qué se gana con `--prove`.

**La búsqueda de errores.** Tres programas inventan código sin parar para intentar desmentir a Fragua:

- `python pruebas/azar/azar.py` altera funciones al azar y, a las que Fragua da por demostradas, les lanza miles de valores.
- `python pruebas/azar/memoria.py` ejecuta las funciones que Fragua acepta en un modo en el que tocar memoria liberada
  corta el programa.
- `python pruebas/azar/structs.py` inventa programas con un `struct` y comprueba al ejecutarlos todo lo que Fragua ha descubierto
  de él. También mira que hagan lo mismo con `--prove` y sin él.

Para saber que `memoria.py` y `structs.py` detectan fallos de verdad, se probaron también con copias del compilador estropeadas a
propósito.

Han encontrado errores reales de los dos tipos, anotados en [CAMBIOS.md](../CAMBIOS.md). En las últimas búsquedas antes de publicar la 0.4 no
encontraron ninguno: de 425 funciones dadas por demostradas no se paró ninguna, de 6.734 ejecutadas ninguna
rompió la memoria, y en 217 programas con `struct` no hubo nada descubierto que fuera falso. Eso es un indicio, no una demostración: la 0.3 también pasó esa búsqueda y daba por buena una promesa falsa.
