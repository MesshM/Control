using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Colmillo.Core.Games;

namespace Colmillo.UI.Pages;

/// <summary>La biblioteca de juegos y quien tiene perfil.</summary>
public partial class GamesPage : PageBase
{
    static GameService Games => App.Current.Games;
    List<Game> _games = [];

    public GamesPage()
    {
        InitializeComponent();
        Games.Changed += OnChanged;
        Unloaded += (_, _) => Games.Changed -= OnChanged;
        Loaded += async (_, _) =>
        {
            _games = await Task.Run(Games.Refresh);
            BuildTiles();
        };
        _games = Games.Library;
        Reload();
        BuildTiles();
    }

    void OnChanged() => Dispatcher.BeginInvoke(() =>
    {
        Reload();
        BuildTiles();
    });

    public override void Reload()
    {
        Loading = true;
        ProfilesOn.IsChecked = Settings.GameProfilesOn;
        ActiveText.Text = Games.Active is { } g
            ? Games.ActiveProfile is not null ? $"Abierto ahora: {g.Name}, con su perfil puesto." : $"Abierto ahora: {g.Name} (sin perfil)."
            : "Ningún juego abierto. Se revisa cada 3 segundos.";
        Loading = false;
    }

    void BuildTiles()
    {
        Tiles.Children.Clear();
        var filter = Filter.Text.Trim();
        var shown = _games.Where(g => filter.Length == 0 || g.Name.Contains(filter, StringComparison.CurrentCultureIgnoreCase))
            // Primero los que tienen perfil.
            .OrderByDescending(g => Games.ProfileFor(g.Id) is not null).ThenBy(g => g.Name, StringComparer.CurrentCultureIgnoreCase);
        foreach (var game in shown) Tiles.Children.Add(Tile(game));
        Empty.Visibility = _games.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    FrameworkElement Tile(Game game)
    {
        var profile = Games.ProfileFor(game.Id);
        var art = new Border
        {
            Height = 120, CornerRadius = new CornerRadius(10, 10, 0, 0), ClipToBounds = true,
            Background = Res("AccentSoft"),
        };
        if (Image(game) is { } image)
            art.Child = new Image { Source = image, Stretch = Stretch.UniformToFill, VerticalAlignment = VerticalAlignment.Top };
        else
            art.Child = new TextBlock { Style = (Style)FindResource("Icon"), Text = "", FontSize = 34, Foreground = Res("Accent600") };

        var running = Games.Active?.Id == game.Id;
        var status = profile is null ? "Sin perfil" : profile.Enabled ? Parts(profile) : "Perfil apagado";
        var body = new StackPanel { Margin = new Thickness(12, 10, 12, 12) };
        body.Children.Add(new TextBlock { Text = game.Name, FontSize = 13.5, FontWeight = FontWeights.Bold, Foreground = Res("Ink800"), TextTrimming = TextTrimming.CharacterEllipsis, ToolTip = game.InstallDir });
        body.Children.Add(new TextBlock { Text = running ? $"{game.Source} · abierto" : game.Source, FontSize = 11.5, Foreground = running ? Res("Ok") : Res("Ink400") });
        body.Children.Add(new TextBlock { Text = status, FontSize = 11.5, Foreground = profile is { Enabled: true } ? Res("Accent600") : Res("Ink400"), TextTrimming = TextTrimming.CharacterEllipsis, Margin = new Thickness(0, 6, 0, 0) });

        var stack = new StackPanel();
        stack.Children.Add(art);
        stack.Children.Add(body);
        var tile = new Border
        {
            Width = 196, Margin = new Thickness(0, 0, 14, 14), CornerRadius = new CornerRadius(10),
            Background = Res("Glass"), BorderBrush = running ? Res("Ok") : Res("Line"), BorderThickness = new Thickness(running ? 2 : 1),
            Cursor = Cursors.Hand, Child = stack, ToolTip = "Configurar su perfil",
        };
        tile.MouseLeftButtonUp += (_, _) => Open(game);
        return tile;
    }

    static string Parts(Core.GameProfile p)
    {
        var parts = new List<string>();
        if (p.UseLighting) parts.Add("luz");
        if (p.UseMouse) parts.Add("mouse");
        if (p.UseGpuTuning || p.UseFans) parts.Add("gráfica");
        if (p.UseMetrics) parts.Add("métricas");
        if (p.UseHeadset) parts.Add("audífono");
        return parts.Count == 0 ? "Perfil sin cambios" : "Cambia " + string.Join(", ", parts);
    }

    void Open(Game game)
    {
        if (Window.GetWindow(this) is MainWindow w) w.Navigate(new GameProfilePage(game), game.Name);
    }

    /// <summary>La caratula de Steam, o el icono del .exe.</summary>
    static ImageSource? Image(Game game)
    {
        try
        {
            if (game.Image is { } path && File.Exists(path))
            {
                var bmp = new BitmapImage();
                bmp.BeginInit();
                bmp.CacheOption = BitmapCacheOption.OnLoad;
                bmp.DecodePixelWidth = 200;
                bmp.UriSource = new Uri(path);
                bmp.EndInit();
                bmp.Freeze();
                return bmp;
            }
            if (game.Exe is { } exe && File.Exists(exe)) return ExeIcon(exe);
        }
        catch (Exception e) when (e is IOException or NotSupportedException or UriFormatException)
        {
        }
        return null;
    }

    [System.Runtime.InteropServices.DllImport("shell32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
    static extern uint ExtractIconEx(string file, int index, out IntPtr large, IntPtr small, uint count);

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern bool DestroyIcon(IntPtr icon);

    static ImageSource? ExeIcon(string exe)
    {
        if (ExtractIconEx(exe, 0, out var icon, IntPtr.Zero, 1) == 0 || icon == IntPtr.Zero) return null;
        try
        {
            var src = Imaging.CreateBitmapSourceFromHIcon(icon, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
            src.Freeze();
            return src;
        }
        finally
        {
            DestroyIcon(icon);
        }
    }

    void ProfilesOn_Changed(object sender, RoutedEventArgs e)
    {
        if (Loading) return;
        Settings.GameProfilesOn = ProfilesOn.IsChecked == true;
        App.Current.SaveSoon();
        Games.Reapply();
    }

    void Add_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new Microsoft.Win32.OpenFileDialog { Filter = "Juegos (*.exe)|*.exe", Title = "Elige el .exe del juego" };
        if (dialog.ShowDialog() != true) return;
        var name = Path.GetFileNameWithoutExtension(dialog.FileName);
        try
        {
            var info = System.Diagnostics.FileVersionInfo.GetVersionInfo(dialog.FileName);
            if (info.ProductName is { Length: > 1 } product) name = product.Trim();
        }
        catch (IOException)
        {
        }
        Settings.CustomGames.Add(new CustomGame { Name = name, Exe = dialog.FileName });
        App.Current.SaveSoon();
        _games = Games.Refresh();
        BuildTiles();
    }

    async void Rescan_Click(object sender, RoutedEventArgs e)
    {
        _games = await Task.Run(Games.Refresh);
        BuildTiles();
    }

    void Filter_Changed(object sender, TextChangedEventArgs e) => BuildTiles();
}
