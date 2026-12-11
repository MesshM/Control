using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using Colmillo.Core;
using Colmillo.Core.Metrics;

namespace Colmillo.UI;

/// <summary>
/// Metricas encima de los juegos, como RivaTuner. Es una ventana transparente, siempre
/// arriba, que no recibe clics ni foco: no se inyecta nada en el juego, asi que no la ven los
/// antitrampas (Vanguard, EAC). Se ve en juegos en ventana sin bordes y en pantalla completa
/// con las optimizaciones de Windows (lo normal en Windows 11); no en pantalla completa
/// exclusiva de DirectX 9/11 antiguos.
/// </summary>
public sealed class MetricsOverlay : Window
{
    const int GwlExStyle = -20;
    const long WsExTransparent = 0x20, WsExToolWindow = 0x80, WsExLayered = 0x80000, WsExNoActivate = 0x08000000;
    static readonly IntPtr HwndTopmost = new(-1);
    const uint SwpNoMove = 0x2, SwpNoSize = 0x1, SwpNoActivate = 0x10;

    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);

    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")]
    static extern IntPtr SetWindowLongPtr(IntPtr hwnd, int index, IntPtr value);

    [DllImport("user32.dll")]
    static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int cx, int cy, uint flags);

    readonly MetricsService _metrics;
    readonly Func<MetricsProfile> _profile;
    readonly Func<bool> _inGame;
    IntPtr _hwnd;

    /// <param name="profile">El perfil vigente (el del juego abierto o el general).</param>
    /// <param name="inGame">Hay un juego de la seccion Juegos abierto (para "solo en juegos").</param>
    public MetricsOverlay(MetricsService metrics, Func<MetricsProfile> profile, Func<bool> inGame)
    {
        _metrics = metrics;
        _profile = profile;
        _inGame = inGame;
        WindowStyle = WindowStyle.None;
        AllowsTransparency = true;
        Background = Brushes.Transparent;
        Topmost = true;
        ShowInTaskbar = false;
        ShowActivated = false;
        Focusable = false;
        IsHitTestVisible = false;
        SizeToContent = SizeToContent.WidthAndHeight;
        WindowStartupLocation = WindowStartupLocation.Manual;
        SourceInitialized += (_, _) =>
        {
            _hwnd = new WindowInteropHelper(this).Handle;
            var ex = (long)GetWindowLongPtr(_hwnd, GwlExStyle);
            SetWindowLongPtr(_hwnd, GwlExStyle, (IntPtr)(ex | WsExTransparent | WsExToolWindow | WsExLayered | WsExNoActivate));
        };
        SizeChanged += (_, _) => Place();
        _metrics.Updated += OnUpdated;
        Closed += (_, _) => _metrics.Updated -= OnUpdated;
        _metrics.Start();
        Closed += (_, _) => _metrics.Stop();
    }

    void OnUpdated(MetricsSnapshot s) => Dispatcher.BeginInvoke(() => Render(s));

    void Render(MetricsSnapshot s)
    {
        var p = _profile();
        // Solo en juegos: el driver cuenta FPS con una app 3D en primer plano, o hay un juego
        // de la seccion Juegos abierto.
        var show = !p.OnlyInGames || s.Gpu?.Fps is not null || _inGame();
        if (!show)
        {
            if (IsVisible) Hide();
            return;
        }
        Content = OverlayView.Build(s, p);
        if (!IsVisible) Show();
        Place();
        // Un juego que pasa a primer plano puede quedar encima: se reafirma cada segundo.
        if (_hwnd != IntPtr.Zero) SetWindowPos(_hwnd, HwndTopmost, 0, 0, 0, 0, SwpNoMove | SwpNoSize | SwpNoActivate);
    }

    /// <summary>En la esquina (o el centro de un borde) elegida del monitor elegido, con su margen.</summary>
    public void Place()
    {
        var p = _profile();
        var area = MonitorArea(p.Monitor);
        // El area viene en pixeles; la ventana se ubica en unidades de WPF.
        var dpi = VisualTreeHelper.GetDpi(this);
        double left = area.Left / dpi.DpiScaleX, top = area.Top / dpi.DpiScaleY;
        double width = area.Width / dpi.DpiScaleX, height = area.Height / dpi.DpiScaleY;
        var corner = p.Corner;
        Left = corner.EndsWith("der") ? left + width - ActualWidth - p.OffsetX
            : corner.EndsWith("centro") ? left + (width - ActualWidth) / 2 + p.OffsetX
            : left + p.OffsetX;
        Top = corner.StartsWith("abajo") ? top + height - ActualHeight - p.OffsetY : top + p.OffsetY;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect
    {
        public int Left, Top, Right, Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct MonitorInfo
    {
        public int Size;
        public NativeRect Monitor, Work;
        public uint Flags;
    }

    delegate bool MonitorEnum(IntPtr monitor, IntPtr hdc, IntPtr rect, IntPtr data);

    [DllImport("user32.dll")]
    static extern bool EnumDisplayMonitors(IntPtr hdc, IntPtr clip, MonitorEnum callback, IntPtr data);

    [DllImport("user32.dll")]
    static extern bool GetMonitorInfo(IntPtr monitor, ref MonitorInfo info);

    /// <summary>Monitores conectados: el principal primero.</summary>
    public static List<Rect> Monitors()
    {
        var list = new List<(Rect Area, bool Primary)>();
        EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (m, _, _, _) =>
        {
            var info = new MonitorInfo { Size = Marshal.SizeOf<MonitorInfo>() };
            if (GetMonitorInfo(m, ref info))
            {
                var r = info.Monitor;
                list.Add((new Rect(r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top), (info.Flags & 1) != 0));
            }
            return true;
        }, IntPtr.Zero);
        return [.. list.OrderByDescending(m => m.Primary).ThenBy(m => m.Area.Left).Select(m => m.Area)];
    }

    static Rect MonitorArea(int index)
    {
        var all = Monitors();
        if (all.Count == 0) return new Rect(0, 0, SystemParameters.PrimaryScreenWidth, SystemParameters.PrimaryScreenHeight);
        return all[Math.Clamp(index, 0, all.Count - 1)];
    }
}
