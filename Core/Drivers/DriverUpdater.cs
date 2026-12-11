using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Runtime.InteropServices;
using System.Security.Cryptography.X509Certificates;
using System.Text.RegularExpressions;
using Microsoft.Win32;

namespace Colmillo.Core.Drivers;

/// <summary>Un driver: lo que hay instalado y lo ultimo que publica el fabricante.</summary>
public sealed record DriverInfo(
    string Kind, string Device, string? Installed, string? Latest, string? Url, string? Size, string? Note)
{
    public bool UpdateAvailable => Url is not null && Latest is not null && (Installed is null || Compare(Latest, Installed) > 0);

    /// <summary>Compara versiones "26.10.1" / "8.09.28.1124" numero a numero.</summary>
    public static int Compare(string a, string b)
    {
        var x = a.Split('.', '-').Select(p => int.TryParse(p, out var n) ? n : 0).ToArray();
        var y = b.Split('.', '-').Select(p => int.TryParse(p, out var n) ? n : 0).ToArray();
        for (var i = 0; i < Math.Max(x.Length, y.Length); i++)
        {
            var c = (i < x.Length ? x[i] : 0).CompareTo(i < y.Length ? y[i] : 0);
            if (c != 0) return c;
        }
        return 0;
    }
}

/// <summary>
/// Busca los drivers de AMD (grafica Radeon y chipset Ryzen) en la pagina oficial, los baja
/// de drivers.amd.com y corre el instalador de AMD. Antes de ejecutar nada comprueba que el
/// archivo este firmado por Advanced Micro Devices (Authenticode valido).
/// <para>
/// La pagina de soporte de amd.com trae los enlaces en el HTML ("Revision Number Adrenalin
/// 26.10.1 WHQL (Recommended)" y el .exe). drivers.amd.com rechaza la descarga sin
/// "Referer: https://www.amd.com/" (redirige a una pagina de error).
/// </para>
/// </summary>
public static partial class DriverUpdater
{
    const string GpuClass = @"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    /// <summary>Si no hay pagina del modelo exacto: el paquete de Adrenalin es el mismo para RX 6000 a 9000.</summary>
    const string FallbackGpuPage = "https://www.amd.com/en/support/downloads/drivers.html/graphics/radeon-rx/radeon-rx-9000-series/amd-radeon-rx-9060-xt.html";
    /// <summary>El paquete de chipset es uno solo para AM4 y AM5; cualquier pagina de chipset lo trae.</summary>
    const string ChipsetPage = "https://www.amd.com/en/support/downloads/drivers.html/chipsets/am4/b550.html";

    static readonly HttpClient Http = CreateClient();

    static HttpClient CreateClient()
    {
        var c = new HttpClient { Timeout = TimeSpan.FromMinutes(30) };
        c.DefaultRequestHeaders.UserAgent.ParseAdd("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36");
        c.DefaultRequestHeaders.AcceptLanguage.ParseAdd("en-US");
        c.DefaultRequestHeaders.Referrer = new Uri("https://www.amd.com/");
        return c;
    }

    public static string Folder => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Colmillo", "Drivers");

    /// <summary>Lo instalado y lo ultimo de cada driver que se puede actualizar en esta PC.</summary>
    public static async Task<List<DriverInfo>> CheckAsync(bool optional, CancellationToken cancel = default)
    {
        var list = new List<DriverInfo>();
        foreach (var gpu in AmdGpus())
            list.Add(await GpuAsync(gpu.Name, gpu.Version, optional, cancel));
        if (IsAmdCpu()) list.Add(await ChipsetAsync(cancel));
        return list;
    }

    /// <summary>Graficas AMD instaladas y la version de AMD Software que dice su driver.</summary>
    static List<(string Name, string? Version)> AmdGpus()
    {
        var result = new List<(string, string?)>();
        using var root = Registry.LocalMachine.OpenSubKey(GpuClass);
        if (root is null) return result;
        foreach (var sub in root.GetSubKeyNames().Where(n => n.All(char.IsDigit)))
        {
            using var k = root.OpenSubKey(sub);
            if (k?.GetValue("MatchingDeviceId") is not string id || !id.Contains("VEN_1002", StringComparison.OrdinalIgnoreCase)) continue;
            var name = k.GetValue("DriverDesc") as string ?? "Radeon";
            if (result.Any(r => r.Item1 == name)) continue;
            result.Add((name, k.GetValue("RadeonSoftwareVersion") as string));
        }
        return result;
    }

    static bool IsAmdCpu() =>
        Registry.GetValue(@"HKEY_LOCAL_MACHINE\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString", "") is string cpu &&
        cpu.Contains("AMD", StringComparison.OrdinalIgnoreCase);

    static string? InstalledProgram(string name)
    {
        foreach (var path in new[] { @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", @"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall" })
        {
            using var root = Registry.LocalMachine.OpenSubKey(path);
            if (root is null) continue;
            foreach (var sub in root.GetSubKeyNames())
            {
                using var k = root.OpenSubKey(sub);
                if (k?.GetValue("DisplayName") is string n && n == name) return k.GetValue("DisplayVersion") as string;
            }
        }
        return null;
    }

    /// <summary>"AMD Radeon RX 9060 XT" -> la pagina de soporte de ese modelo.</summary>
    static string? GpuPage(string name)
    {
        var m = RxModel().Match(name);
        if (!m.Success) return null;
        var model = m.Groups[1].Value;
        var series = $"radeon-rx-{model[0]}000-series";
        var slug = "amd-radeon-rx-" + Regex.Replace(model.ToLowerInvariant().Trim(), @"\s+", "-");
        return $"https://www.amd.com/en/support/downloads/drivers.html/graphics/radeon-rx/{series}/{slug}.html";
    }

    static async Task<DriverInfo> GpuAsync(string name, string? installed, bool optional, CancellationToken cancel)
    {
        string? html = null;
        foreach (var page in new[] { GpuPage(name), FallbackGpuPage }.OfType<string>().Distinct())
        {
            html = await GetAsync(page, cancel);
            if (html?.Contains("drivers.amd.com", StringComparison.OrdinalIgnoreCase) == true) break;
        }
        if (html is null) return new DriverInfo("Gráfica", name, installed, null, null, null, "No se pudo leer amd.com.");
        // Cada paquete: "Revision Number Adrenalin 26.10.1 WHQL (Recommended) File Size 887 MB ..." y su enlace.
        var text = Plain(html);
        var revisions = Revision().Matches(text).Select(m => (Version: m.Groups[1].Value, Channel: m.Groups[2].Value, Size: m.Groups[3].Value)).ToList();
        var links = FullPackage().Matches(html).Select(m => m.Value).Distinct().ToList();
        (string Version, string Channel, string Size)? pick = null;
        foreach (var r in revisions.DistinctBy(r => r.Version))
        {
            if (!optional && !r.Channel.Contains("Recommended", StringComparison.OrdinalIgnoreCase)) continue;
            if (pick is null || DriverInfo.Compare(r.Version, pick.Value.Version) > 0) pick = r;
        }
        if (pick is not { } p) return new DriverInfo("Gráfica", name, installed, null, null, null, "amd.com no mostró un driver para esta gráfica.");
        var url = links.FirstOrDefault(l => l.Contains($"-{p.Version}-", StringComparison.OrdinalIgnoreCase));
        var channel = p.Channel.Contains("Recommended", StringComparison.OrdinalIgnoreCase) ? "recomendado" : "opcional";
        return new DriverInfo("Gráfica", name, installed, p.Version, url, p.Size, $"AMD Software: Adrenalin Edition {p.Version} ({channel})");
    }

    static async Task<DriverInfo> ChipsetAsync(CancellationToken cancel)
    {
        var installed = InstalledProgram("AMD Chipset Software");
        var html = await GetAsync(ChipsetPage, cancel);
        var m = html is null ? null : Chipset().Match(html);
        if (m is not { Success: true }) return new DriverInfo("Chipset", "AMD Ryzen", installed, null, null, null, "No se pudo leer amd.com.");
        return new DriverInfo("Chipset", "AMD Ryzen", installed, m.Groups[1].Value, m.Value, null, $"AMD Chipset Software {m.Groups[1].Value}");
    }

    static async Task<string?> GetAsync(string url, CancellationToken cancel)
    {
        try
        {
            return await Http.GetStringAsync(url, cancel);
        }
        catch (Exception e) when (e is HttpRequestException or TaskCanceledException)
        {
            return null;
        }
    }

    static string Plain(string html) =>
        Regex.Replace(System.Net.WebUtility.HtmlDecode(Regex.Replace(html, "<[^>]+>", " ")), @"\s+", " ");

    /// <summary>Baja el instalador (con progreso de 0 a 1). Si ya estaba completo, no lo vuelve a bajar.</summary>
    public static async Task<string> DownloadAsync(DriverInfo driver, IProgress<double> progress, CancellationToken cancel)
    {
        Directory.CreateDirectory(Folder);
        var file = Path.Combine(Folder, Path.GetFileName(new Uri(driver.Url!).LocalPath));
        using var response = await Http.GetAsync(driver.Url, HttpCompletionOption.ResponseHeadersRead, cancel);
        response.EnsureSuccessStatusCode();
        if (response.Content.Headers.ContentType?.MediaType?.Contains("html") == true)
            throw new IOException("amd.com no entregó el archivo (pidió una página en vez del instalador).");
        var total = response.Content.Headers.ContentLength ?? 0;
        if (File.Exists(file) && total > 0 && new FileInfo(file).Length == total)
        {
            progress.Report(1);
            return file;
        }
        var partial = file + ".parcial";
        await using (var source = await response.Content.ReadAsStreamAsync(cancel))
        await using (var target = File.Create(partial))
        {
            var buffer = new byte[1 << 16];
            long done = 0;
            int n;
            while ((n = await source.ReadAsync(buffer, cancel)) > 0)
            {
                await target.WriteAsync(buffer.AsMemory(0, n), cancel);
                done += n;
                if (total > 0) progress.Report((double)done / total);
            }
        }
        File.Move(partial, file, overwrite: true);
        return file;
    }

    /// <summary>Null si el archivo tiene una firma valida de Advanced Micro Devices; si no, el motivo.</summary>
    public static string? VerifyAmdSignature(string file)
    {
        if (!TrustValid(file)) return "La firma digital del archivo no es válida.";
        try
        {
#pragma warning disable SYSLIB0057 // CreateFromSignedFile: es lo que da el firmante de un PE
            using var cert = new X509Certificate2(X509Certificate.CreateFromSignedFile(file));
#pragma warning restore SYSLIB0057
            return cert.Subject.Contains("Advanced Micro Devices", StringComparison.OrdinalIgnoreCase)
                ? null
                : $"El archivo está firmado por otro ({cert.GetNameInfo(X509NameType.SimpleName, false)}).";
        }
        catch (System.Security.Cryptography.CryptographicException)
        {
            return "El archivo no está firmado.";
        }
    }

    /// <summary>
    /// Corre el instalador de AMD como administrador. "abrir": el de siempre, con sus opciones;
    /// "silenciosa": sin preguntas (-INSTALL en Adrenalin, /S en el de chipset).
    /// </summary>
    public static Process? Install(DriverInfo driver, string file, bool silent)
    {
        var args = !silent ? "" : driver.Kind == "Gráfica" ? "-INSTALL" : "/S";
        return Process.Start(new ProcessStartInfo(file, args) { UseShellExecute = true, Verb = "runas" });
    }

    // ---------- WinVerifyTrust ----------

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct FileInfoData
    {
        public int Size;
        public string Path;
        public IntPtr Handle;
        public IntPtr KnownSubject;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct TrustData
    {
        public int Size;
        public IntPtr PolicyCallback, SipClient;
        public int UiChoice, RevocationChecks, UnionChoice;
        public IntPtr File;
        public int StateAction;
        public IntPtr StateData, UrlReference;
        public int ProvFlags, UiContext;
        public IntPtr SignatureSettings;
    }

    [DllImport("wintrust.dll", CharSet = CharSet.Unicode)]
    static extern int WinVerifyTrust(IntPtr hwnd, ref Guid action, ref TrustData data);

    static bool TrustValid(string file)
    {
        var info = new FileInfoData { Size = Marshal.SizeOf<FileInfoData>(), Path = file };
        var infoPtr = Marshal.AllocHGlobal(info.Size);
        Marshal.StructureToPtr(info, infoPtr, false);
        try
        {
            var data = new TrustData
            {
                Size = Marshal.SizeOf<TrustData>(),
                UiChoice = 2, // sin UI
                RevocationChecks = 0,
                UnionChoice = 1, // archivo
                File = infoPtr,
                StateAction = 0,
            };
            var action = new Guid("00AAC56B-CD44-11d0-8CC2-00C04FC295EE"); // WINTRUST_ACTION_GENERIC_VERIFY_V2
            return WinVerifyTrust(IntPtr.Zero, ref action, ref data) == 0;
        }
        finally
        {
            Marshal.DestroyStructure<FileInfoData>(infoPtr);
            Marshal.FreeHGlobal(infoPtr);
        }
    }

    [GeneratedRegex(@"\bRX\s*(\d{4}\s*(?:XTX|XT|GRE)?)", RegexOptions.IgnoreCase)]
    private static partial Regex RxModel();

    [GeneratedRegex(@"Revision Number Adrenalin (\d+\.\d+\.\d+)\s*\w*\s*\(([^)]+)\) File Size (\S+ \S+)", RegexOptions.IgnoreCase)]
    private static partial Regex Revision();

    [GeneratedRegex(@"https://drivers\.amd\.com/drivers/whql-amd-software-adrenalin-edition-[\d.]+-win11-[a-z]\.exe", RegexOptions.IgnoreCase)]
    private static partial Regex FullPackage();

    [GeneratedRegex(@"https://drivers\.amd\.com/drivers/amd_chipset_software_([\d.]+)\.exe", RegexOptions.IgnoreCase)]
    private static partial Regex Chipset();
}
