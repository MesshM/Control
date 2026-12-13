# Control

Una sola app liviana para controlar la PC: el mouse **Razer Cobra**, la luz de la RAM
**Kingston FURY**, la gráfica **Gigabyte RX 9060 XT** (luz, ventiladores, overclock y
métricas) y los audífonos **Logitech G432**. Reemplaza a Razer Synapse, Kingston FURY CTRL,
MSI Center, MSI Afterburner + RivaTuner, Gigabyte Control Center, el ajuste de AMD Adrenalin
y Logitech G HUB. Sin cuentas ni telemetría.

Escrita en **Rust** (egui), un solo ejecutable de ~12 MB sin runtime. Antes se llamaba
Colmillo (C#/WPF, último código en la etiqueta `csharp-v0.7.0`).

## Qué hace

- **Iluminación**: mouse, RAM y gráfica todos juntos (arrancan el efecto en el mismo
  instante) o por separado. RAM: los 20 efectos de MSI Center y FURY CTRL (estático, respiración,
  espectro, arcoíris, onda, dinámico, cometa, llama, crepúsculo, latido, corriente eléctrica,
  cuenta regresiva, Fury, recorrido, deslizar, cruz, serpiente, lluvia y fuegos artificiales),
  con paleta propia y color de fondo. Gráfica: estático, respiración, destello, doble
  destello y ciclo. Detecta y cierra lo que pisa la luz (Synapse, FURY CTRL, Mystic Light, GCC).
- **Mouse**: hasta 5 etapas de DPI, sondeo 125/500/1000 Hz, distancia de despegue (como la Calibración de Synapse),
  botones (capa normal y
  Hypershift: teclas, multimedia, DPI, doble clic, turbo, macros y abrir programas), macros
  (grabador de teclado y clics, 4 modos) y puntero de Windows (velocidad, precisión, rueda,
  doble clic, tamaño, estela, esquemas). Aviso en pantalla al apretar el botón de DPI.
- **Gráfica**: curva de ventilador de 5 puntos arrastrable con cero RPM; perfiles del driver
  (Silencioso, Equilibrado, Rage), overclock y undervolt automáticos y **ajuste manual como
  Adrenalin** (frecuencia, voltaje, VRAM, tiempos de memoria, límite de potencia). Perfil y
  curva propia conviven (el driver no lo permite directo: ver PROTOCOLO.md). **Perfiles de
  overclock** con nombre: se guardan desde el ajuste manual y se ponen o se quitan ("Sin
  overclock", la gráfica de fábrica) con un clic en la página o desde el icono de la bandeja;
  el puesto se reaplica al iniciar.
- **Métricas**: FPS (actual, promedio, 1 % y 0,1 % bajo, mínimo, máximo, tiempo de cuadro y
  gráfico), gráfica, CPU (uso, reloj, temperatura, consumo, por núcleo) y RAM, **medidos como
  MSI Afterburner y RivaTuner** (ingeniería inversa de `RTHAL.dll` y `RTSSHooks64.dll`), en un
  overlay encima de los juegos que no inyecta nada (seguro con antitrampas). `Ctrl+Shift+O`.
- **Audífonos G432**: ecualizador de 5 bandas en el propio audífono, volumen de salida y
  micrófono.
- **Juegos**: detecta Steam, Epic, GOG, Riot, Ubisoft y EA; cada juego puede tener su luz,
  mouse, gráfica, overlay y ecualizador, que se ponen al abrirlo y vuelven al cerrarlo.
- **Drivers de AMD** (Radeon y chipset) desde amd.com con firma verificada, y
  **actualizaciones** de Control desde GitHub con SHA-256.

## Instalar

Bajá `Control.exe` de [Releases](https://github.com/MesshM/Control/releases/latest) y corré
`Control.exe --instalar` una vez como administrador: se copia a
`%LOCALAPPDATA%\Programs\Control`, crea el acceso del menú Inicio y las tareas que lo abren
elevado sin UAC (la RAM, la temperatura del CPU y los FPS por ETW lo necesitan). Si había
Colmillo, adopta sus ajustes y lo retira. La luz de la RAM necesita **PawnIO**
(`winget install namazso.PawnIO`).

## Compilar

```
cargo build --release
```

Sale `target\release\control.exe`. Necesita Rust (MSVC) y el SDK de Windows (para el ícono).

## Cómo está armado

```
src/razer.rs, mouse.rs        Cobra: protocolo y servicio
src/ram.rs, pawnio.rs         RAM por SMBus (PawnIO) con la secuencia de MSI Center
src/gpulight.rs               luz Gigabyte por I2C de ADL
src/adlx.rs, gpu.rs           ADLX: ventiladores, perfiles, ajuste manual, métricas
src/cpu.rs, frametimes.rs     CPU y FPS como Afterburner/RivaTuner
src/metrics.rs, render.rs,
layered.rs, overlay.rs        métricas, dibujo y overlay
src/headset.rs                G432 (EQ Conexant y volumen por WASAPI)
src/input.rs                  macros, hooks, F13-F24, Ctrl+Shift+O
src/games.rs                  biblioteca y perfiles por juego
src/system.rs, tray.rs, app.rs   instalación, tareas, bandeja, arranque
src/ui/                       interfaz (egui)
```

Los protocolos y de dónde salió cada uno están en [PROTOCOLO.md](PROTOCOLO.md).

## Limitaciones

- Solo el Cobra cableado, la RX 9060 XT de Gigabyte (luz) y gráficas AMD con ADLX.
- El overlay no se ve en pantalla completa exclusiva de DX9/DX11 antiguos.
