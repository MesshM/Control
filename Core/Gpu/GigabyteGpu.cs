using System.Runtime.InteropServices;
using Colmillo.Core.Razer;

namespace Colmillo.Core.Gpu;

/// <summary>
/// Efectos, con los numeros de la interfaz de Gigabyte (GvLedEx.LedEffect). El firmware usa
/// otros: ver <see cref="GigabyteGpu"/>.FirmwareEffect. Se guardan asi en los ajustes.
/// </summary>
public enum GpuEffect
{
    Off = 0,
    Static = 1,
    Pulse = 2,
    Flash = 3,
    DoubleFlash = 4,
    Cycle = 5,
}

/// <summary>
/// Luz de las graficas Gigabyte con el controlador RGB Fusion nuevo (RX 9060 XT y
/// otras con "UiId 1" en el device.db de Gigabyte). Va por I2C de la API del driver de
/// AMD (ADL), linea 1, direccion 0x75, con paquetes de 64 bytes. Sacado de ucVga.dll de
/// Gigabyte Control Center (GvLedApiEx/I2CApiEx). Ver PROTOCOLO.md.
/// <para>
/// No queda nada cargado entre usos: cada <see cref="Open"/> carga atiadlxx.dll y
/// <see cref="Dispose"/> la libera.
/// </para>
/// </summary>
public sealed unsafe class GigabyteGpu : IDisposable
{
    const int Line = 1;
    const int Address = 0x75 << 1;
    const int ActionRead = 1, ActionWrite = 2;
    // Velocidades del bus en kHz, las mismas que usa Gigabyte.
    const int WriteSpeed = 50, ReadSpeed = 100;
    const int PacketSize = 64;
    // 0x10 (version) tambien existe, pero el controlador responde una sola lectura por
    // sesion de ADL: la siguiente falla hasta reabrir. Solo se lee el modelo.
    // No se usa 0x18 ("LedAPPClose"): Gigabyte Control Center lo manda solo al cerrarse, para
    // que la tarjeta vuelva a su efecto guardado. Colmillo lo mandaba antes de cada 0x12 y la
    // tarjeta volvia a lo guardado encima del cambio: por eso la luz no respondia.
    const byte CmdModel = 0x11, CmdSet = 0x12, CmdSave = 0x13;

    [StructLayout(LayoutKind.Sequential)]
    struct AdlI2C
    {
        public int Size, Line, Address, Offset, Action, Speed, DataSize;
        public byte* Data;
    }

    readonly IntPtr _lib;
    readonly IntPtr _ctx;
    readonly delegate* unmanaged<IntPtr, int, AdlI2C*, int> _i2c;
    readonly delegate* unmanaged<IntPtr, int> _destroy;

    public int Adapter { get; private set; } = -1;

    GigabyteGpu(IntPtr lib, IntPtr ctx)
    {
        _lib = lib;
        _ctx = ctx;
        _i2c = (delegate* unmanaged<IntPtr, int, AdlI2C*, int>)NativeLibrary.GetExport(lib, "ADL2_Display_WriteAndReadI2C");
        _destroy = (delegate* unmanaged<IntPtr, int>)NativeLibrary.GetExport(lib, "ADL2_Main_Control_Destroy");
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Ansi)]
    struct AdapterInfo
    {
        public int Size, Index;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Udid;
        public int Bus, Device, Function, Vendor;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Display;
        public int Present, Exist;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string DriverPath;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string DriverPathExt;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Pnp;
        public int OsDisplayIndex;
    }

    /// <summary>
    /// Tras una lectura que falla, el controlador rechaza las escrituras durante ~0,6 s (probado
    /// con sesiones nuevas cada 280 ms: falla, falla, responde). Se espera eso antes de seguir.
    /// </summary>
    static readonly TimeSpan BusyAfterFailedRead = TimeSpan.FromMilliseconds(700);

    /// <summary>
    /// Abre ADL y busca la grafica. Con <paramref name="adapter"/> (de una apertura
    /// anterior) no vuelve a buscar. Devuelve null si no hay driver de AMD o ninguna
    /// grafica responde con el controlador de Gigabyte.
    /// <para>
    /// Una grafica aparece como un adaptador por salida (en esta PC, cinco). Antes se probaban
    /// todos en la misma sesion de ADL, pero una lectura fallida deja al controlador sin
    /// atender: se podia quedar con un adaptador cuya respuesta era basura. Ahora cada
    /// adaptador se prueba en una sesion propia, solo los de Gigabyte (SUBSYS ....1458), y el
    /// modelo que contesta tiene que ser el SSID de la tarjeta.
    /// </para>
    /// </summary>
    public static GigabyteGpu? Open(int? adapter = null)
    {
        if (adapter is not null) return OpenSession(adapter.Value);
        foreach (var (index, ssid) in Candidates())
        {
            byte[]? model;
            using (var probe = OpenSession(index))
            {
                if (probe is null) return null;
                model = probe.Query(index, CmdModel);
            }
            if (model is not null && (model[2] | model[3]) != 0 && (ssid == 0 || (model[2] << 8 | model[3]) == ssid))
            {
                DeviceLog.Write($"Gráfica: controlador de luz en el adaptador {index} (modelo {model[2]:X2}{model[3]:X2})");
                // La sesion de la deteccion ya hizo su unica lectura: se entrega una limpia.
                return OpenSession(index);
            }
            Thread.Sleep(BusyAfterFailedRead);
        }
        return null;
    }

    /// <summary>Adaptadores AMD de Gigabyte (activos primero) y el SSID que tiene que contestar el modelo.</summary>
    static List<(int Index, int Ssid)> Candidates()
    {
        if (!NativeLibrary.TryLoad("atiadlxx.dll", out var lib)) return [];
        var result = new List<(int Index, int Ssid, bool Active)>();
        try
        {
            var create = (delegate* unmanaged<delegate* unmanaged<int, IntPtr>, int, IntPtr*, int>)NativeLibrary.GetExport(lib, "ADL2_Main_Control_Create");
            var destroy = (delegate* unmanaged<IntPtr, int>)NativeLibrary.GetExport(lib, "ADL2_Main_Control_Destroy");
            var count = (delegate* unmanaged<IntPtr, int*, int>)NativeLibrary.GetExport(lib, "ADL2_Adapter_NumberOfAdapters_Get");
            var info = (delegate* unmanaged<IntPtr, IntPtr, int, int>)NativeLibrary.GetExport(lib, "ADL2_Adapter_AdapterInfo_Get");
            var active = (delegate* unmanaged<IntPtr, int, int*, int>)NativeLibrary.GetExport(lib, "ADL2_Adapter_Active_Get");
            IntPtr ctx;
            if (create(&Alloc, 1, &ctx) != 0) return [];
            try
            {
                int n;
                if (count(ctx, &n) != 0 || n <= 0) return [];
                var size = Marshal.SizeOf<AdapterInfo>();
                var buffer = Marshal.AllocHGlobal(size * n);
                try
                {
                    // Sin la lista se prueban todos sin exigir el SSID.
                    if (info(ctx, buffer, size * n) != 0) return [.. Enumerable.Range(0, n).Select(i => (i, 0))];
                    for (var i = 0; i < n; i++)
                    {
                        var a = Marshal.PtrToStructure<AdapterInfo>(buffer + i * size);
                        // "PCI_VEN_1002&DEV_7590&SUBSYS_24291458&...": SSID 2429, fabricante 1458 (Gigabyte).
                        var m = System.Text.RegularExpressions.Regex.Match(a.Udid ?? "", "SUBSYS_([0-9A-F]{4})1458",
                            System.Text.RegularExpressions.RegexOptions.IgnoreCase);
                        if (!m.Success) continue;
                        int on;
                        var isActive = active(ctx, a.Index, &on) == 0 && on != 0;
                        result.Add((a.Index, Convert.ToInt32(m.Groups[1].Value, 16), isActive));
                    }
                }
                finally
                {
                    Marshal.FreeHGlobal(buffer);
                }
            }
            finally
            {
                destroy(ctx);
            }
        }
        catch (EntryPointNotFoundException)
        {
            return [];
        }
        finally
        {
            NativeLibrary.Free(lib);
        }
        return [.. result.OrderByDescending(r => r.Active).ThenBy(r => r.Index).Select(r => (r.Index, r.Ssid))];
    }

    /// <summary>Una sesion de ADL para un adaptador ya conocido.</summary>
    static GigabyteGpu? OpenSession(int adapter)
    {
        if (!NativeLibrary.TryLoad("atiadlxx.dll", out var lib)) return null;
        try
        {
            var create = (delegate* unmanaged<delegate* unmanaged<int, IntPtr>, int, IntPtr*, int>)NativeLibrary.GetExport(lib, "ADL2_Main_Control_Create");
            IntPtr ctx;
            if (create(&Alloc, 1, &ctx) == 0) return new GigabyteGpu(lib, ctx) { Adapter = adapter };
        }
        catch (EntryPointNotFoundException)
        {
        }
        NativeLibrary.Free(lib);
        return null;
    }

    /// <summary>
    /// Cambia el efecto al instante (no se guarda en la grafica: ver <see cref="Save"/>).
    /// Brillo 0-100 y velocidad 1-5, como el resto de Colmillo; el firmware usa 0-10.
    /// </summary>
    /// <param name="start">Se llama justo antes del comando que arranca el efecto (sincronia).</param>
    public bool Apply(GpuEffect effect, Rgb color, int brightness, int speed, Action? start = null)
    {
        // Como GvLedApiEx.LedSet de Gigabyte con un solo paquete (UiId 1): solo 0x12.
        var c = effect == GpuEffect.Off ? default : color.ToLed();
        var p = Packet(CmdSet);
        p[2] = FirmwareEffect(effect);
        p[3] = (byte)(Math.Clamp(speed, 1, 5) * 2);
        p[4] = (byte)Math.Clamp((int)Math.Round(brightness / 10.0), 0, 10);
        p[5] = c.R;
        p[6] = c.G;
        p[7] = c.B;
        start?.Invoke();
        return Write(p);
    }

    /// <summary>Id del firmware (GvLedApiEx.MatchExEffectId): destello y ciclo no son los de la interfaz.</summary>
    static byte FirmwareEffect(GpuEffect effect) => effect switch
    {
        GpuEffect.Static => 1,
        GpuEffect.Pulse => 2,
        GpuEffect.Flash => 5,
        GpuEffect.DoubleFlash => 3,
        GpuEffect.Cycle => 7,
        _ => 0,
    };

    /// <summary>Guarda el efecto actual en la memoria de la grafica (sigue sin Colmillo).</summary>
    public bool Save() => Write(Packet(CmdSave));

    static byte[] Packet(byte command)
    {
        var p = new byte[PacketSize];
        p[0] = command;
        p[1] = 1;
        return p;
    }

    bool Write(byte[] packet)
    {
        // Gigabyte reintenta una vez; el bus a veces rechaza la primera escritura, y despues de
        // una lectura fallida el controlador no atiende por ~0,6 s.
        for (var i = 0; i < 4; i++)
        {
            var r = Transfer(Adapter, ActionWrite, WriteSpeed, packet);
            if (r == 0)
            {
                Thread.Sleep(120);
                return true;
            }
            LastError = r;
            Thread.Sleep(i == 0 ? 30 : (int)BusyAfterFailedRead.TotalMilliseconds);
        }
        return false;
    }

    /// <summary>Codigo de ADL de la ultima escritura que fallo (para el registro).</summary>
    public int LastError { get; private set; }

    /// <summary>Comando de lectura: se escribe el pedido y se leen 4 bytes de respuesta.</summary>
    byte[]? Query(int adapter, byte command)
    {
        if (Transfer(adapter, ActionWrite, WriteSpeed, Packet(command)) != 0) return null;
        Thread.Sleep(50);
        var answer = new byte[4];
        var ok = Transfer(adapter, ActionRead, ReadSpeed, answer) == 0;
        Thread.Sleep(200);
        return ok ? answer : null;
    }

    int Transfer(int adapter, int action, int speed, byte[] data)
    {
        fixed (byte* p = data)
        {
            var r = new AdlI2C
            {
                Size = sizeof(AdlI2C),
                Line = Line,
                Address = Address,
                Action = action,
                Speed = speed,
                DataSize = data.Length,
                Data = p,
            };
            return _i2c(_ctx, adapter, &r);
        }
    }

    [UnmanagedCallersOnly]
    static IntPtr Alloc(int size) => Marshal.AllocCoTaskMem(size);

    bool _disposed;

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        _destroy(_ctx);
        NativeLibrary.Free(_lib);
    }
}
