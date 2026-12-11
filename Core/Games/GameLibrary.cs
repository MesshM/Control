using System.IO;
using System.Text.Json;
using System.Text.RegularExpressions;
using Microsoft.Win32;

namespace Colmillo.Core.Games;

/// <summary>Un juego instalado. Id: "tienda:clave", estable entre reinicios.</summary>
public sealed record Game(string Id, string Name, string Source, string InstallDir, string? Exe = null, string? Image = null);

/// <summary>Un juego agregado a mano (cualquier .exe).</summary>
public sealed class CustomGame
{
    public string Name { get; set; } = "";
    public string Exe { get; set; } = "";
}

/// <summary>
/// Busca los juegos instalados leyendo lo que dejan las tiendas en disco y en el registro:
/// Steam (libraryfolders.vdf y appmanifest_*.acf), Epic (Manifests\*.item), GOG, Riot,
/// Ubisoft Connect y EA. No abre ninguna tienda ni usa la red.
/// </summary>
public static partial class GameLibrary
{
    /// <summary>Herramientas de Steam que no son juegos (Wallpaper Engine corre todo el tiempo).</summary>
    static readonly HashSet<string> SteamTools = ["228980", "1070560", "1391110", "1628350", "1493710", "250820", "1826330", "431960"];

    public static List<Game> Scan(IEnumerable<CustomGame> custom)
    {
        var games = new List<Game>();
        void Try(Action scan)
        {
            try { scan(); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException or System.Security.SecurityException)
            {
            }
        }
        Try(() => Steam(games));
        Try(() => Epic(games));
        Try(() => Gog(games));
        Try(() => Riot(games));
        Try(() => Ubisoft(games));
        Try(() => Ea(games));
        foreach (var c in custom)
            if (File.Exists(c.Exe))
                games.Add(new Game($"exe:{c.Exe.ToLowerInvariant()}", c.Name, "Agregado", Path.GetDirectoryName(c.Exe)!, c.Exe));
        return [.. games
            .Where(g => Directory.Exists(g.InstallDir))
            .GroupBy(g => g.Id).Select(g => g.First())
            .OrderBy(g => g.Name, StringComparer.CurrentCultureIgnoreCase)];
    }

    static void Steam(List<Game> games)
    {
        var steam = Registry.GetValue(@"HKEY_CURRENT_USER\Software\Valve\Steam", "SteamPath", null) as string;
        if (steam is null) return;
        steam = steam.Replace('/', '\\');
        var libraries = new List<string> { steam };
        var vdf = Path.Combine(steam, "steamapps", "libraryfolders.vdf");
        if (File.Exists(vdf))
            foreach (Match m in VdfPath().Matches(File.ReadAllText(vdf)))
                libraries.Add(m.Groups[1].Value.Replace(@"\\", @"\"));
        foreach (var library in libraries.Distinct(StringComparer.OrdinalIgnoreCase))
        {
            var apps = Path.Combine(library, "steamapps");
            if (!Directory.Exists(apps)) continue;
            foreach (var acf in Directory.EnumerateFiles(apps, "appmanifest_*.acf"))
            {
                var text = File.ReadAllText(acf);
                var id = Field(text, "appid");
                var name = Field(text, "name");
                var dir = Field(text, "installdir");
                if (id is null || name is null || dir is null || SteamTools.Contains(id)) continue;
                if (name.StartsWith("Proton", StringComparison.OrdinalIgnoreCase) || name.StartsWith("Steam Linux Runtime", StringComparison.OrdinalIgnoreCase)) continue;
                games.Add(new Game($"steam:{id}", name, "Steam", Path.Combine(apps, "common", dir), Image: SteamImage(steam, id)));
            }
        }
    }

    /// <summary>La caratula que Steam ya tiene descargada (vertical si esta, si no la cabecera).</summary>
    static string? SteamImage(string steam, string id)
    {
        var cache = Path.Combine(steam, "appcache", "librarycache");
        foreach (var path in new[]
        {
            Path.Combine(cache, id, "library_600x900.jpg"), Path.Combine(cache, $"{id}_library_600x900.jpg"),
            Path.Combine(cache, id, "header.jpg"), Path.Combine(cache, $"{id}_header.jpg"),
        })
            if (File.Exists(path)) return path;
        return null;
    }

    static string? Field(string acf, string key)
    {
        var m = Regex.Match(acf, $"\"{key}\"\\s+\"([^\"]*)\"", RegexOptions.IgnoreCase);
        return m.Success ? m.Groups[1].Value : null;
    }

    static void Epic(List<Game> games)
    {
        var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), @"Epic\EpicGamesLauncher\Data\Manifests");
        if (!Directory.Exists(dir)) return;
        foreach (var item in Directory.EnumerateFiles(dir, "*.item"))
        {
            using var doc = JsonDocument.Parse(File.ReadAllText(item));
            var r = doc.RootElement;
            if (r.TryGetProperty("bIsIncompleteInstall", out var inc) && inc.ValueKind == JsonValueKind.True) continue;
            // El Unreal Engine y los complementos tambien tienen manifiesto: solo "games".
            if (r.TryGetProperty("AppCategories", out var cats) && cats.ValueKind == JsonValueKind.Array &&
                !cats.EnumerateArray().Any(c => c.GetString() == "games")) continue;
            var name = r.TryGetProperty("DisplayName", out var n) ? n.GetString() : null;
            var location = r.TryGetProperty("InstallLocation", out var l) ? l.GetString() : null;
            var app = r.TryGetProperty("AppName", out var a) ? a.GetString() : null;
            var exe = r.TryGetProperty("LaunchExecutable", out var e) ? e.GetString() : null;
            if (name is null || location is null || app is null) continue;
            games.Add(new Game($"epic:{app}", name, "Epic Games", location, exe is { Length: > 0 } ? Path.Combine(location, exe) : null));
        }
    }

    static void Gog(List<Game> games)
    {
        using var root = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\WOW6432Node\GOG.com\Games");
        if (root is null) return;
        foreach (var id in root.GetSubKeyNames())
        {
            using var k = root.OpenSubKey(id);
            if (k?.GetValue("gameName") is not string name || k.GetValue("path") is not string path) continue;
            games.Add(new Game($"gog:{id}", name, "GOG", path, k.GetValue("exe") as string));
        }
    }

    static void Riot(List<Game> games)
    {
        var meta = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), @"Riot Games\Metadata");
        if (!Directory.Exists(meta)) return;
        foreach (var yaml in Directory.EnumerateFiles(meta, "*.product_settings.yaml", SearchOption.AllDirectories))
        {
            var m = Regex.Match(File.ReadAllText(yaml), "product_install_full_path:\\s*\"([^\"]+)\"");
            if (!m.Success) continue;
            var product = Path.GetFileName(yaml).Split('.')[0];
            var pbe = yaml.Contains(".pbe.", StringComparison.OrdinalIgnoreCase);
            var name = product switch
            {
                "valorant" => "VALORANT",
                "league_of_legends" => "League of Legends",
                "teamfighttactics" => "Teamfight Tactics",
                "bacon" => "Legends of Runeterra",
                "lion" => "2XKO",
                _ => product,
            } + (pbe ? " (PBE)" : "");
            games.Add(new Game($"riot:{Path.GetFileName(Path.GetDirectoryName(yaml))}", name, "Riot", m.Groups[1].Value.Replace('/', '\\')));
        }
    }

    static void Ubisoft(List<Game> games)
    {
        using var root = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs");
        if (root is null) return;
        foreach (var id in root.GetSubKeyNames())
        {
            using var k = root.OpenSubKey(id);
            if (k?.GetValue("InstallDir") is not string dir) continue;
            dir = dir.Replace('/', '\\').TrimEnd('\\');
            games.Add(new Game($"ubisoft:{id}", Path.GetFileName(dir), "Ubisoft", dir));
        }
    }

    static void Ea(List<Game> games)
    {
        using var root = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\WOW6432Node\EA Games");
        if (root is null) return;
        foreach (var name in root.GetSubKeyNames())
        {
            using var k = root.OpenSubKey(name);
            if (k?.GetValue("Install Dir") is not string dir) continue;
            games.Add(new Game($"ea:{name}", name, "EA", dir.TrimEnd('\\')));
        }
    }

    [GeneratedRegex("\"path\"\\s+\"([^\"]+)\"", RegexOptions.IgnoreCase)]
    private static partial Regex VdfPath();
}
