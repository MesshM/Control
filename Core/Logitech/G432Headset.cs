using System.IO;
using Colmillo.Core.Hid;
using Microsoft.Win32.SafeHandles;

namespace Colmillo.Core.Logitech;

/// <summary>Una banda del ecualizador: filtro de pico en esta frecuencia.</summary>
public sealed class EqBand
{
    public int Frequency { get; set; }
    /// <summary>Ancho: mas alto, mas angosto.</summary>
    public double Q { get; set; } = 1;
    /// <summary>dB, de -12 a +12.</summary>
    public double Gain { get; set; }

    public EqBand() { }
    public EqBand(int frequency, double q, double gain) => (Frequency, Q, Gain) = (frequency, q, gain);
}

/// <summary>
/// Audifonos Logitech G432 (USB, VID 046D PID 0A9C). El adaptador USB es un DSP Conexant
/// CX2089x con un ecualizador de 5 bandas en hardware: G HUB lo maneja con su
/// logi_audio_conexant.dll, que escribe la memoria del chip por HID. Ver PROTOCOLO.md.
/// <para>
/// Reporte de salida 4 (39 bytes): <c>04 modo largo dirH dirL datos...</c>; modo 00 leer RAM,
/// 40 escribir RAM, 20 leer EEPROM. Respuesta en el reporte de entrada 5 (35 bytes):
/// <c>05 datos...</c>. El sonido envolvente DTS y la reduccion de ruido no son del
/// audifono: los hace el driver de audio de G HUB en Windows.
/// </para>
/// </summary>
public sealed class G432Headset : IDisposable
{
    public const ushort VendorId = 0x046D, ProductId = 0x0A9C;
    public const int Bands = 5;
    const int OutLength = 39, InLength = 35;
    const byte ReportOut = 4, ReportIn = 5;
    const byte ReadRam = 0x00, WriteRam = 0x40, ReadEeprom = 0x20;
    /// <summary>Perfil de EQ activo (bits 0-1): el chip tiene cuatro juegos de coeficientes.</summary>
    const ushort RegProfile = 0x1152;
    /// <summary>
    /// Bit 0: el DSP toma los coeficientes nuevos (y lo baja al terminar). Los otros bits son
    /// del firmware y cambian con el audio (0x80 en silencio, 0x92 sonando): hay que
    /// conservarlos. Escribir 0x81 fijo cortaba el audio hasta reabrir el dispositivo.
    /// </summary>
    const ushort RegApply = 0x1154;
    /// <summary>Coeficientes: 0x37 bytes por perfil (5 bandas de 11) desde aca.</summary>
    const ushort CoefBase = 0x0FE9;
    /// <summary>Parametros de las bandas que guardo G HUB (frecuencia, Q y ganancia, 8 bytes cada una).</summary>
    const ushort EepromBands = 0x3F3C;
    const int SampleRate = 48000;

    readonly SafeFileHandle _handle;
    readonly FileStream _stream;

    G432Headset(SafeFileHandle handle)
    {
        _handle = handle;
        _stream = new FileStream(handle, FileAccess.ReadWrite, 0, isAsync: true);
    }

    /// <summary>Null si no esta conectado. Es la coleccion HID con reportes de 39/35 bytes.</summary>
    public static G432Headset? Open()
    {
        foreach (var path in HidNative.EnumerateHidPaths())
        {
            if (!path.Contains("vid_046d&pid_0a9c", StringComparison.OrdinalIgnoreCase)) continue;
            var h = HidNative.CreateFile(path, 0xC0000000, HidNative.FILE_SHARE_READ | HidNative.FILE_SHARE_WRITE,
                IntPtr.Zero, HidNative.OPEN_EXISTING, 0x40000000 /* OVERLAPPED */, IntPtr.Zero);
            if (h.IsInvalid) continue;
            if (HidNative.HidD_GetPreparsedData(h, out var pre))
            {
                HidNative.HidP_GetCaps(pre, out var caps);
                HidNative.HidD_FreePreparsedData(pre);
                if (caps.OutputReportByteLength == OutLength && caps.InputReportByteLength == InLength)
                    return new G432Headset(h);
            }
            h.Dispose();
        }
        return null;
    }

    byte[] Request(byte mode, ushort address, byte length, ReadOnlySpan<byte> data = default)
    {
        var p = new byte[OutLength];
        p[0] = ReportOut;
        p[1] = mode;
        p[2] = length;
        p[3] = (byte)(address >> 8);
        p[4] = (byte)address;
        data.CopyTo(p.AsSpan(5));
        return p;
    }

    void Write(byte[] packet)
    {
        using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(1));
        _stream.WriteAsync(packet, cts.Token).AsTask().GetAwaiter().GetResult();
    }

    /// <summary>Lee <paramref name="length"/> bytes (hasta 34) de la RAM o la EEPROM del chip.</summary>
    byte[] Read(byte mode, ushort address, byte length)
    {
        Write(Request(mode, address, length));
        var buffer = new byte[InLength];
        var deadline = DateTime.UtcNow.AddMilliseconds(400);
        while (DateTime.UtcNow < deadline)
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromMilliseconds(300));
            int n;
            try
            {
                n = _stream.ReadAsync(buffer, cts.Token).AsTask().GetAwaiter().GetResult();
            }
            catch (OperationCanceledException)
            {
                break;
            }
            // Por la misma interfaz llegan los botones de volumen (otros reportes): se saltan.
            if (n > 0 && buffer[0] == ReportIn) return buffer[1..(1 + length)];
        }
        throw new IOException("El audífono no respondió.");
    }

    /// <summary>Perfil de EQ en uso (0-3).</summary>
    public int ActiveProfile() => Read(ReadRam, RegProfile, 1)[0] & 3;

    /// <summary>Las bandas que dejo guardadas G HUB, para arrancar desde ahi la primera vez.</summary>
    public List<EqBand> ReadSavedBands()
    {
        var bands = new List<EqBand>();
        for (var i = 0; i < Bands; i++)
        {
            var b = Read(ReadEeprom, (ushort)(EepromBands + i * 8), 8);
            var freq = b[0] | b[1] << 8;
            var q = (short)(b[2] | b[3] << 8) / 256.0;
            var gain = (short)(b[4] | b[5] << 8) / 256.0;
            if (freq is < 20 or > 20000 || q <= 0) return [];
            bands.Add(new EqBand(freq, q, gain));
        }
        return bands;
    }

    /// <summary>
    /// Escribe las 5 bandas en el perfil activo y las aplica. Con <paramref name="enabled"/> en
    /// false, el EQ queda plano (filtros que no cambian nada).
    /// </summary>
    public void SetEqualizer(IReadOnlyList<EqBand> bands, bool enabled)
    {
        var profile = ActiveProfile();
        // G HUB lee el registro de aplicar antes de escribir (si el DSP sigue ocupado, espera).
        for (var i = 0; i < 5 && (Read(ReadRam, RegApply, 1)[0] & 1) != 0; i++) Thread.Sleep(40);
        for (var i = 0; i < Bands; i++)
        {
            var band = i < bands.Count && enabled ? bands[i] : new EqBand(1000, 1, 0);
            var address = (ushort)(CoefBase + profile * 0x37 + i * 0x0B);
            Write(Request(WriteRam, address, 0x0B, Coefficients(band)));
        }
        // Como G HUB (escritura de un bit en logi_audio_conexant.dll): leer, prender el bit 0,
        // escribir, y 200 ms para que el DSP termine.
        var apply = Read(ReadRam, RegApply, 1)[0];
        Write(Request(WriteRam, RegApply, 1, [(byte)(apply | 1)]));
        Thread.Sleep(200);
    }

    /// <summary>
    /// Filtro de pico (RBJ) a 48 kHz en el formato del chip: b0, b1, b2, -a1, -a2 como enteros
    /// de 16 bits con escala 2^(15-s), y detras s + 2. s se elige para que entre el
    /// coeficiente mas grande (lo mismo que calcula logi_audio_conexant.dll).
    /// </summary>
    public static byte[] Coefficients(EqBand band)
    {
        var gain = Math.Clamp(band.Gain, -12, 12);
        var freq = Math.Clamp(band.Frequency, 20, 20000);
        var q = Math.Clamp(band.Q, 0.1, 20);
        double b0 = 1, b1 = 0, b2 = 0, a1 = 0, a2 = 0;
        if (Math.Abs(gain) >= 0.01)
        {
            var a = Math.Pow(10, gain / 40);
            var w = 2 * Math.PI * freq / SampleRate;
            var alpha = Math.Sin(w) / (2 * q);
            var a0 = 1 + alpha / a;
            b0 = (1 + alpha * a) / a0;
            b1 = -2 * Math.Cos(w) / a0;
            b2 = (1 - alpha * a) / a0;
            a1 = -2 * Math.Cos(w) / a0;
            a2 = (1 - alpha / a) / a0;
        }
        double[] c = [b0, b1, b2, -a1, -a2];
        var max = c.Max(Math.Abs);
        var shift = max > 0 ? (int)Math.Floor(Math.Log2(max)) + 1 : 1;
        shift = Math.Max(shift, 1);
        var scale = Math.Pow(2, 15 - shift);
        var bytes = new byte[11];
        for (var i = 0; i < 5; i++)
        {
            var v = (short)Math.Clamp(Math.Round(c[i] * scale), short.MinValue, short.MaxValue);
            bytes[i * 2] = (byte)v;
            bytes[i * 2 + 1] = (byte)(v >> 8);
        }
        bytes[10] = (byte)(shift + 2);
        return bytes;
    }

    public void Dispose()
    {
        _stream.Dispose();
        _handle.Dispose();
    }
}
