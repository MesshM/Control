using System.Diagnostics;
using System.Runtime.InteropServices;

namespace Colmillo.Core.Metrics;

/// <summary>Estadisticas de cuadros de la ventana en primer plano (lo que muestra el overlay).</summary>
public sealed record FrameStats(
    int ProcessId,
    double Fps,
    double Average,
    double Low1,
    double Low01,
    double Min,
    double Max,
    double FrameTimeMs,
    float[] Recent);

/// <summary>
/// Tiempos de cuadro como PresentMon: escucha por ETW los eventos de "Present" que el sistema
/// registra por cada cuadro (DXGI para DirectX 10-12, D3D9, y DxgKrnl para Vulkan/OpenGL),
/// del proceso que esta en primer plano. No toca el juego (seguro con antitrampas).
/// <para>
/// Necesita administrador (Colmillo corre elevado por la RAM). Sin eso, el overlay sigue con
/// los FPS que da el driver de AMD, sin 1 % bajo ni tiempo de cuadro.
/// </para>
/// </summary>
public sealed unsafe class FrameTimes : IDisposable
{
    const string SessionName = "Colmillo-Cuadros";
    /// <summary>Cuanto historial entra en el promedio y en los "bajos" (como RTSS: una ventana movil).</summary>
    static readonly TimeSpan Window = TimeSpan.FromSeconds(30);

    static readonly Guid Dxgi = new("CA11C036-0102-4A2D-A6AD-F03CFED5D3C9");
    static readonly Guid D3D9 = new("783ACA0A-790E-4D7F-8451-AA850511C6B9");
    static readonly Guid DxgKrnl = new("802EC45A-1E99-4B83-9920-87C98277BA9D");
    // Present::Start de DXGI (42) y de D3D9 (1). DxgKrnl: Present_Info (184), Flip_Info (168) y
    // FlipMultiPlaneOverlay_Info (252); se usa uno solo por proceso (ver Source).
    const ushort DxgiPresent = 42, D3D9Present = 1;
    const ushort KrnlPresent = 184, KrnlFlip = 168, KrnlMpoFlip = 252;
    // Las mascaras de PresentMon: DxgKrnl Base | Present (sin Performance: en algunas
    // versiones de Windows filtrar por ella tiene costo), DXGI Events | Analytic.
    const ulong KrnlKeywords = 0x1 | 0x8000000;
    const ulong DxgiKeywords = 0x8000000000000002;

    readonly object _gate = new();
    readonly Queue<(long Ticks, double Ms)> _frames = new();
    readonly Thread? _thread;
    ulong _session;
    ulong _trace = InvalidTrace;
    int _pid;
    long _last;
    int _source;
    long _sourceSeen;
    GCHandle _self;

    const ulong InvalidTrace = ulong.MaxValue;

    /// <summary>Null si no se pudo abrir la sesion de ETW (sin administrador, o no la deja Windows).</summary>
    public static FrameTimes? Start()
    {
        var f = new FrameTimes();
        if (f._session != 0) return f;
        f.Dispose();
        return null;
    }

    FrameTimes()
    {
        // Si Colmillo se cerro mal, la sesion anterior sigue abierta: se para antes.
        Stop(SessionName);
        var props = Properties(out var buffer);
        try
        {
            if (StartTraceW(out _session, SessionName, props) != 0)
            {
                _session = 0;
                return;
            }
        }
        finally
        {
            Marshal.FreeHGlobal(buffer);
        }
        Enable(Dxgi, DxgiKeywords);
        Enable(D3D9, 0);
        Enable(DxgKrnl, KrnlKeywords);

        _self = GCHandle.Alloc(this);
        var log = new EventTraceLogfile
        {
            LoggerName = SessionName,
            ProcessTraceMode = ProcessTraceModeRealTime | ProcessTraceModeEventRecord,
            EventRecordCallback = (IntPtr)(delegate* unmanaged<EventRecord*, void>)&OnEvent,
            Context = GCHandle.ToIntPtr(_self),
        };
        _trace = OpenTraceW(ref log);
        if (_trace == InvalidTrace)
        {
            Stop(SessionName);
            _session = 0;
            return;
        }
        var trace = _trace;
        _thread = new Thread(() =>
        {
            var handle = trace;
            ProcessTrace(&handle, 1, IntPtr.Zero, IntPtr.Zero);
        }) { IsBackground = true, Name = "cuadros" };
        _thread.Start();
    }

    void Enable(Guid provider, ulong keywords)
    {
        var p = provider;
        EnableTraceEx2(_session, ref p, 1 /* ENABLE */, 4 /* informacion */, keywords, 0, 0, IntPtr.Zero);
    }

    [UnmanagedCallersOnly]
    static void OnEvent(EventRecord* e)
    {
        if (e->UserContext == IntPtr.Zero) return;
        if (GCHandle.FromIntPtr(e->UserContext).Target is FrameTimes f) f.Handle(e);
    }

    readonly long[] _seen = new long[4];

    /// <summary>Eventos recibidos de cada fuente, de cualquier proceso (para el registro).</summary>
    public string Counts => $"DXGI {_seen[3]}, D3D9 {_seen[2]}, DxgKrnl {_seen[1]}";

    void Handle(EventRecord* e)
    {
        var h = &e->Header;
        var id = h->Id;
        // Prioridad: DXGI > D3D9 > DxgKrnl. Un cuadro de DXGI tambien genera eventos de DxgKrnl;
        // si se contaran todos se duplicarian.
        var source = h->ProviderId == Dxgi && id == DxgiPresent ? 3
            : h->ProviderId == D3D9 && id == D3D9Present ? 2
            : h->ProviderId == DxgKrnl && id is KrnlPresent or KrnlFlip or KrnlMpoFlip ? 1
            : 0;
        if (source == 0) return;
        Interlocked.Increment(ref _seen[source]);
        if (h->ProcessId != Volatile.Read(ref _pid)) return;
        var now = h->TimeStamp;
        lock (_gate)
        {
            // Una fuente mejor que aparece manda; una peor se ignora salvo que la mejor calle 2 s.
            var stale = now - _sourceSeen > Stopwatch.Frequency * 2;
            if (source > _source || stale && source != _source)
            {
                _source = source;
                _last = 0;
            }
            if (source != _source) return;
            // Con DxgKrnl un mismo cuadro puede dar Present_Info y Flip: se queda con uno.
            if (source == 1 && _krnlId != id)
            {
                if (_krnlId != 0 && !stale) return;
                _krnlId = id;
            }
            _sourceSeen = now;
            if (_last != 0)
            {
                var ms = (now - _last) * 1000.0 / Stopwatch.Frequency;
                if (ms is > 0.05 and < 2000) _frames.Enqueue((now, ms));
            }
            _last = now;
            var oldest = now - (long)(Window.TotalSeconds * Stopwatch.Frequency);
            while (_frames.Count > 0 && _frames.Peek().Ticks < oldest) _frames.Dequeue();
        }
    }

    ushort _krnlId;

    /// <summary>Cambia el proceso medido (el de la ventana en primer plano) y borra lo anterior.</summary>
    public void Track(int pid)
    {
        if (Volatile.Read(ref _pid) == pid) return;
        lock (_gate)
        {
            _pid = pid;
            _frames.Clear();
            _last = 0;
            _source = 0;
            _krnlId = 0;
        }
    }

    /// <summary>Lo de los ultimos 30 s. Null si el proceso no presento cuadros hace 2 s.</summary>
    public FrameStats? Read()
    {
        (long Ticks, double Ms)[] frames;
        int pid;
        lock (_gate)
        {
            frames = [.. _frames];
            pid = _pid;
        }
        var now = Stopwatch.GetTimestamp();
        if (frames.Length < 2 || now - frames[^1].Ticks > Stopwatch.Frequency * 2) return null;

        var second = now - Stopwatch.Frequency;
        var lastSecond = frames.Where(f => f.Ticks >= second).ToArray();
        var fps = lastSecond.Length;
        var frameTime = lastSecond.Length > 0 ? lastSecond.Average(f => f.Ms) : frames[^1].Ms;

        var sorted = frames.Select(f => f.Ms).Order().ToArray();
        var total = sorted.Sum();
        var average = sorted.Length * 1000.0 / total;
        // "1 % bajo": los FPS del percentil 99 de tiempo de cuadro (el 1 % de cuadros mas lentos).
        var low1 = 1000.0 / Percentile(sorted, 0.99);
        var low01 = 1000.0 / Percentile(sorted, 0.999);

        // Minimo y maximo por segundo (por cuadro serian picos sin sentido).
        var perSecond = frames.GroupBy(f => (now - f.Ticks) / Stopwatch.Frequency).Where(g => g.Key > 0).Select(g => g.Count()).ToArray();
        var min = perSecond.Length > 0 ? perSecond.Min() : fps;
        var max = perSecond.Length > 0 ? perSecond.Max() : fps;

        var recent = frames.Skip(Math.Max(0, frames.Length - 160)).Select(f => (float)f.Ms).ToArray();
        return new FrameStats(pid, fps, average, low1, low01, min, Math.Max(max, fps), frameTime, recent);
    }

    static double Percentile(double[] sorted, double p)
    {
        var i = Math.Clamp((int)Math.Ceiling(p * sorted.Length) - 1, 0, sorted.Length - 1);
        return sorted[i];
    }

    public void Dispose()
    {
        if (_session != 0) Stop(SessionName);
        if (_trace != InvalidTrace) CloseTrace(_trace);
        _session = 0;
        _trace = InvalidTrace;
        _thread?.Join(TimeSpan.FromSeconds(2));
        if (_self.IsAllocated) _self.Free();
    }

    // ---------- ETW ----------

    const uint WnodeFlagTracedGuid = 0x20000;
    const uint EventTraceRealTimeMode = 0x100;
    const uint ProcessTraceModeRealTime = 0x100, ProcessTraceModeEventRecord = 0x10000000;
    const uint ControlStop = 1;

    [StructLayout(LayoutKind.Sequential)]
    struct WnodeHeader
    {
        public uint BufferSize, ProviderId;
        public ulong HistoricalContext;
        public long TimeStamp;
        public Guid Guid;
        public uint ClientContext, Flags;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct TraceProperties
    {
        public WnodeHeader Wnode;
        public uint BufferSize, MinimumBuffers, MaximumBuffers, MaximumFileSize, LogFileMode, FlushTimer, EnableFlags;
        public int AgeLimit;
        public uint NumberOfBuffers, FreeBuffers, EventsLost, BuffersWritten, LogBuffersLost, RealTimeBuffersLost;
        public IntPtr LoggerThreadId;
        public uint LogFileNameOffset, LoggerNameOffset;
    }

    /// <summary>EVENT_TRACE_PROPERTIES con lugar para el nombre detras (asi lo pide la API).</summary>
    static IntPtr Properties(out IntPtr buffer)
    {
        var size = Marshal.SizeOf<TraceProperties>() + 1024;
        buffer = Marshal.AllocHGlobal(size);
        new Span<byte>((void*)buffer, size).Clear();
        var p = (TraceProperties*)buffer;
        p->Wnode.BufferSize = (uint)size;
        p->Wnode.Flags = WnodeFlagTracedGuid;
        // 1: marcas de tiempo en QPC, las mismas que Stopwatch.
        p->Wnode.ClientContext = 1;
        p->LogFileMode = EventTraceRealTimeMode;
        p->BufferSize = 64;
        p->FlushTimer = 1;
        p->LoggerNameOffset = (uint)Marshal.SizeOf<TraceProperties>();
        return buffer;
    }

    static void Stop(string name)
    {
        var props = Properties(out var buffer);
        try
        {
            ControlTraceW(0, name, props, ControlStop);
        }
        finally
        {
            Marshal.FreeHGlobal(buffer);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    struct EventHeader
    {
        public ushort Size, HeaderType, Flags, EventProperty;
        public int ThreadId, ProcessId;
        public long TimeStamp;
        public Guid ProviderId;
        public ushort Id;
        public byte Version, Channel, Level, Opcode;
        public ushort Task;
        public ulong Keyword;
        public ulong ProcessorTime;
        public Guid ActivityId;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct EventRecord
    {
        public EventHeader Header;
        public uint BufferContext;
        public ushort ExtendedDataCount, UserDataLength;
        public IntPtr ExtendedData, UserData, UserContext;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct EventTraceLogfile
    {
        public string? LogFileName;
        public string LoggerName;
        public long CurrentTime;
        public uint BuffersRead;
        public uint ProcessTraceMode;
        // EVENT_TRACE CurrentEvent (88 bytes en x64) y TRACE_LOGFILE_HEADER LogfileHeader (280).
        public fixed byte CurrentEvent[88];
        public fixed byte LogfileHeader[280];
        public IntPtr BufferCallback;
        public uint BufferSize, Filled, EventsLost;
        public IntPtr EventRecordCallback;
        public uint IsKernelTrace;
        public IntPtr Context;
    }

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern int StartTraceW(out ulong session, string name, IntPtr properties);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern int ControlTraceW(ulong session, string name, IntPtr properties, uint control);

    [DllImport("advapi32.dll")]
    static extern int EnableTraceEx2(ulong session, ref Guid provider, uint control, byte level, ulong any, ulong all, uint timeout, IntPtr parameters);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern ulong OpenTraceW(ref EventTraceLogfile log);

    [DllImport("advapi32.dll")]
    static extern int ProcessTrace(ulong* handles, uint count, IntPtr start, IntPtr end);

    [DllImport("advapi32.dll")]
    static extern int CloseTrace(ulong handle);
}
