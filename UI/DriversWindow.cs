using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Colmillo.Core.Drivers;

namespace Colmillo.UI;

/// <summary>
/// Busca, baja e instala los drivers de AMD. La abre el instalador de Colmillo al terminar
/// (Colmillo.exe --drivers) y el boton de Ajustes.
/// </summary>
public sealed class DriversWindow : Window
{
    readonly StackPanel _rows = new();
    readonly TextBlock _status = new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 14, 0, 0) };
    readonly ProgressBar _progress = new() { Height = 6, Margin = new Thickness(0, 10, 0, 0), Maximum = 1, Visibility = Visibility.Collapsed };
    readonly Button _go;
    readonly CheckBox _optional;
    readonly RadioButton _open, _silent;
    readonly bool _auto;
    readonly Dictionary<DriverInfo, CheckBox> _picks = [];
    CancellationTokenSource? _cancel;

    /// <param name="auto">Desde el instalador: busca solo y, si hay algo, lo deja marcado para instalar.</param>
    public DriversWindow(bool auto, bool silent)
    {
        _auto = auto;
        Title = "Colmillo · Drivers";
        Width = 620;
        SizeToContent = SizeToContent.Height;
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        ResizeMode = ResizeMode.NoResize;
        Background = (Brush)FindResource("Canvas");
        FontFamily = (FontFamily)FindResource("Sans");
        Icon = new System.Windows.Media.Imaging.BitmapImage(new Uri("pack://application:,,,/Assets/colmillo.ico"));

        var root = new StackPanel { Margin = new Thickness(26, 22, 26, 22) };
        root.Children.Add(new TextBlock { Style = (Style)FindResource("H1"), Text = "Drivers", FontSize = 24 });
        root.Children.Add(new TextBlock
        {
            Style = (Style)FindResource("Sub"), Margin = new Thickness(0, 4, 0, 16), TextWrapping = TextWrapping.Wrap,
            Text = "Colmillo busca en amd.com los drivers de tu gráfica Radeon y del chipset Ryzen, los baja de drivers.amd.com y, antes de abrirlos, comprueba que estén firmados por AMD.",
        });
        root.Children.Add(new Border { Style = (Style)FindResource("Card"), Child = _rows });

        var options = new StackPanel { Margin = new Thickness(0, 16, 0, 0) };
        options.Children.Add(new TextBlock { Style = (Style)FindResource("Label"), Text = "CÓMO INSTALAR", Margin = new Thickness(2, 0, 0, 6) });
        var modes = new WrapPanel();
        _open = new RadioButton { Style = (Style)FindResource("Segment"), GroupName = "mode", Content = "Abrir el instalador de AMD (eliges las opciones)", IsChecked = !silent };
        _silent = new RadioButton { Style = (Style)FindResource("Segment"), GroupName = "mode", Content = "Sin preguntas", IsChecked = silent };
        modes.Children.Add(_open);
        modes.Children.Add(_silent);
        options.Children.Add(modes);
        _optional = new CheckBox
        {
            Style = (Style)FindResource("Switch"), Margin = new Thickness(0, 14, 0, 0),
            Content = new TextBlock { Style = (Style)FindResource("Body"), Text = "Incluir versiones opcionales de Adrenalin (más nuevas, menos probadas)" },
        };
        _optional.Checked += async (_, _) => await CheckAsync();
        _optional.Unchecked += async (_, _) => await CheckAsync();
        options.Children.Add(_optional);
        root.Children.Add(options);
        root.Children.Add(_progress);
        root.Children.Add(_status);

        var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0, 18, 0, 0) };
        var close = new Button { Style = (Style)FindResource("Outline"), Content = "Cerrar", Margin = new Thickness(0, 0, 10, 0) };
        close.Click += (_, _) => Close();
        _go = new Button { Style = (Style)FindResource("Cta"), Content = "Descargar e instalar", IsEnabled = false };
        _go.Click += async (_, _) => await InstallAsync();
        buttons.Children.Add(close);
        buttons.Children.Add(_go);
        root.Children.Add(buttons);
        Content = root;

        Closed += (_, _) => _cancel?.Cancel();
        Loaded += async (_, _) => await CheckAsync();
    }

    async Task CheckAsync()
    {
        _go.IsEnabled = false;
        _rows.Children.Clear();
        _picks.Clear();
        _rows.Children.Add(new TextBlock { Style = (Style)FindResource("Body"), Text = "Buscando en amd.com…" });
        var list = await DriverUpdater.CheckAsync(_optional.IsChecked == true);
        _rows.Children.Clear();
        if (list.Count == 0)
            _rows.Children.Add(new TextBlock { Style = (Style)FindResource("Body"), Text = "No hay una gráfica ni un procesador de AMD para actualizar." });
        foreach (var d in list) _rows.Children.Add(Row(d));
        var pending = _picks.Count(p => p.Value.IsChecked == true);
        _go.IsEnabled = pending > 0;
        _status.Text = pending > 0 ? "Hay drivers nuevos. Se instalan de a uno; la pantalla puede parpadear con el de la gráfica." : "Todo al día.";
        // Desde el instalador y sin nada que hacer, no hace falta que la ventana quede abierta.
        if (_auto && pending == 0 && list.All(d => d.Latest is not null))
        {
            await Task.Delay(2500);
            Close();
        }
    }

    FrameworkElement Row(DriverInfo d)
    {
        var grid = new DockPanel { Margin = new Thickness(0, 4, 0, 8) };
        var texts = new StackPanel();
        texts.Children.Add(new TextBlock { Style = (Style)FindResource("Body"), FontWeight = FontWeights.Bold, Text = $"{d.Kind} · {d.Device}" });
        var line = d.Latest is null
            ? d.Note ?? "Sin datos"
            : d.UpdateAvailable
                ? $"Instalado: {d.Installed ?? "ninguno"}  →  nuevo: {d.Latest}{(d.Size is null ? "" : $" ({d.Size})")}"
                : $"Al día ({d.Installed})";
        texts.Children.Add(new TextBlock { Style = (Style)FindResource("Sub"), FontSize = 12.5, Text = line, TextWrapping = TextWrapping.Wrap });
        if (d.UpdateAvailable && d.Note is not null)
            texts.Children.Add(new TextBlock { Style = (Style)FindResource("Sub"), FontSize = 12, Text = d.Note });
        if (d.UpdateAvailable)
        {
            var pick = new CheckBox { Style = (Style)FindResource("Switch"), IsChecked = true, VerticalAlignment = VerticalAlignment.Center };
            pick.Checked += (_, _) => _go.IsEnabled = true;
            pick.Unchecked += (_, _) => _go.IsEnabled = _picks.Values.Any(c => c.IsChecked == true);
            _picks[d] = pick;
            DockPanel.SetDock(pick, Dock.Right);
            grid.Children.Add(pick);
        }
        grid.Children.Add(texts);
        return grid;
    }

    async Task InstallAsync()
    {
        _go.IsEnabled = false;
        _cancel = new CancellationTokenSource();
        var silent = _silent.IsChecked == true;
        foreach (var (driver, pick) in _picks.ToList())
        {
            if (pick.IsChecked != true) continue;
            try
            {
                _progress.Visibility = Visibility.Visible;
                _status.Text = $"Bajando {driver.Note ?? driver.Kind}…";
                var progress = new Progress<double>(v =>
                {
                    _progress.Value = v;
                    _status.Text = $"Bajando {driver.Note ?? driver.Kind}… {v:P0}";
                });
                var file = await DriverUpdater.DownloadAsync(driver, progress, _cancel.Token);
                _status.Text = "Comprobando la firma de AMD…";
                if (await Task.Run(() => DriverUpdater.VerifyAmdSignature(file)) is { } bad)
                {
                    _status.Text = $"No se instaló {driver.Kind.ToLowerInvariant()}: {bad} Se borró el archivo.";
                    File.Delete(file);
                    continue;
                }
                _status.Text = silent ? $"Instalando {driver.Note ?? driver.Kind} sin preguntas…" : $"Abriendo el instalador de AMD ({driver.Note ?? driver.Kind})…";
                using var p = DriverUpdater.Install(driver, file, silent);
                if (p is not null) await p.WaitForExitAsync(_cancel.Token);
                Core.DeviceLog.Write($"Drivers: {driver.Note} instalado ({(silent ? "silencioso" : "con el instalador de AMD")})");
                pick.IsChecked = false;
            }
            catch (System.ComponentModel.Win32Exception)
            {
                _status.Text = "Se canceló el permiso de administrador: no se instaló.";
                break;
            }
            catch (Exception e) when (e is IOException or System.Net.Http.HttpRequestException or TaskCanceledException or OperationCanceledException)
            {
                _status.Text = $"No se pudo bajar: {e.Message}";
                break;
            }
        }
        _progress.Visibility = Visibility.Collapsed;
        if (!_status.Text.StartsWith("No ") && !_status.Text.StartsWith("Se canceló"))
            _status.Text = "Listo. Si el instalador de AMD lo pide, reinicia la PC.";
        _go.IsEnabled = _picks.Values.Any(c => c.IsChecked == true);
    }
}
