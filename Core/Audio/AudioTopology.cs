using System.Runtime.InteropServices;

namespace Colmillo.Core.Audio;

/// <summary>Un control de volumen del hardware de audio (una parte de la topologia de WASAPI).</summary>
public sealed class HardwareVolume
{
    readonly AudioTopology.IAudioVolumeLevel _level;
    readonly AudioTopology.IAudioMute? _mute;

    internal HardwareVolume(string name, string path, AudioTopology.IAudioVolumeLevel level, AudioTopology.IAudioMute? mute)
    {
        Name = name;
        Path = path;
        _level = level;
        _mute = mute;
        _level.GetLevelRange(0, out var min, out var max, out _);
        MinDb = min;
        MaxDb = max;
    }

    public string Name { get; }
    /// <summary>Por donde se llego (para el registro).</summary>
    public string Path { get; }
    public float MinDb { get; }
    public float MaxDb { get; }

    public float Db
    {
        get
        {
            _level.GetLevel(0, out var db);
            return db;
        }
        set
        {
            var ctx = Guid.Empty;
            _level.GetChannelCount(out var channels);
            for (uint c = 0; c < channels; c++) _level.SetLevel(c, Math.Clamp(value, MinDb, MaxDb), ref ctx);
        }
    }

    /// <summary>0-100 lineal en dB entre el minimo y el maximo del control.</summary>
    public int Percent
    {
        get => MaxDb > MinDb ? (int)Math.Round((Db - MinDb) / (MaxDb - MinDb) * 100) : 0;
        set => Db = MinDb + (MaxDb - MinDb) * Math.Clamp(value, 0, 100) / 100f;
    }

    public bool? Muted
    {
        get
        {
            if (_mute is null) return null;
            _mute.GetMute(out var m);
            return m;
        }
        set
        {
            if (_mute is null || value is null) return;
            var ctx = Guid.Empty;
            _mute.SetMute(value.Value, ref ctx);
        }
    }
}

/// <summary>
/// Recorre la topologia del hardware de audio (IDeviceTopology de WASAPI) de un
/// dispositivo USB y entrega sus controles de volumen: el del microfono y el de la salida.
/// Son los mismos que muestra Windows en "Niveles", pero sin depender del nombre que tenga
/// el endpoint (el usuario puede haberlo renombrado).
/// <para>
/// El G432 no tiene sidetone en hardware: su topologia USB es ADC-Mute-Volume-AGC hacia la
/// captura y Volume-Mute-DAC hacia la salida, sin mezcla del microfono en la salida.
/// </para>
/// </summary>
public static class AudioTopology
{
    /// <summary>
    /// Primer control de volumen del camino de captura (<paramref name="capture"/>) o de salida
    /// del dispositivo de audio cuyo adaptador se llama como <paramref name="adapterName"/>.
    /// </summary>
    public static HardwareVolume? Find(string adapterName, bool capture)
    {
        try
        {
            var enumerator = (IMMDeviceEnumerator)new MMDeviceEnumerator();
            enumerator.EnumAudioEndpoints(capture ? EDataFlow.Capture : EDataFlow.Render, DeviceStateActive, out var devices);
            devices.GetCount(out var count);
            for (uint i = 0; i < count; i++)
            {
                devices.Item(i, out var device);
                if (!Matches(device, adapterName)) continue;
                var iid = typeof(IDeviceTopology).GUID;
                if (device.Activate(ref iid, ClsctxAll, IntPtr.Zero, out var obj) != 0) continue;
                var topology = (IDeviceTopology)obj;
                topology.GetConnector(0, out var endpointConnector);
                endpointConnector.GetConnectedTo(out var adapterConnector);
                // Desde el conector del adaptador hacia atras: ahi estan las subunidades del camino.
                if (Walk((IPart)adapterConnector, "", [], 0) is { } found) return found;
            }
        }
        catch (Exception e) when (e is COMException or InvalidCastException)
        {
        }
        return null;
    }

    static HardwareVolume? Walk(IPart part, string path, HashSet<uint> seen, int depth)
    {
        part.GetLocalId(out var localId);
        if (!seen.Add(localId) || depth > 24) return null;
        part.GetName(out var name);
        var here = $"{path}/{name}";
        if (Activate<IAudioVolumeLevel>(part) is { } volume)
            return new HardwareVolume(name, here, volume, MuteNear(part));
        if (part.EnumPartsIncoming(out var incoming) != 0 || incoming is null) return null;
        incoming.GetCount(out var n);
        for (uint i = 0; i < n; i++)
        {
            incoming.GetPart(i, out var next);
            if (Walk(next, here, seen, depth + 1) is { } v) return v;
        }
        return null;
    }

    /// <summary>El mute va en una subunidad vecina del volumen (antes o despues).</summary>
    static IAudioMute? MuteNear(IPart part)
    {
        if (Activate<IAudioMute>(part) is { } m) return m;
        foreach (var outgoing in new[] { true, false })
        {
            var r = outgoing ? part.EnumPartsOutgoing(out var list) : part.EnumPartsIncoming(out list);
            if (r != 0 || list is null) continue;
            list.GetCount(out var n);
            for (uint i = 0; i < n; i++)
            {
                list.GetPart(i, out var next);
                if (Activate<IAudioMute>(next) is { } mute) return mute;
            }
        }
        return null;
    }

    static bool Matches(IMMDevice device, string adapterName)
    {
        // El endpoint se llama "Altavoces" o como lo renombre el usuario: se mira el nombre
        // del adaptador, que es el del producto USB.
        device.OpenPropertyStore(0, out var store);
        var key = AdapterNameKey;
        if (store.GetValue(ref key, out var value) != 0) return false;
        try
        {
            var s = value.vt == 31 ? Marshal.PtrToStringUni(value.p) : null;
            return s is not null && s.Contains(adapterName, StringComparison.OrdinalIgnoreCase);
        }
        finally
        {
            PropVariantClear(ref value);
        }
    }

    static T? Activate<T>(IPart part) where T : class
    {
        var iid = typeof(T).GUID;
        return part.Activate(ClsctxAll, ref iid, out var obj) == 0 ? obj as T : null;
    }

    const uint DeviceStateActive = 1;
    const uint ClsctxAll = 0x17;

    // PKEY_DeviceInterface_FriendlyName: el nombre del adaptador ("Logitech G432 Gaming Headset").
    static PropertyKey AdapterNameKey = new() { fmtid = new Guid("026e516e-b814-414b-83cd-856d6fef4822"), pid = 2 };

    [DllImport("ole32.dll")]
    static extern int PropVariantClear(ref PropVariant pvar);

    [StructLayout(LayoutKind.Sequential)]
    struct PropertyKey
    {
        public Guid fmtid;
        public int pid;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct PropVariant
    {
        public ushort vt;
        public ushort r1, r2, r3;
        public IntPtr p;
        public IntPtr p2;
    }

    enum EDataFlow { Render, Capture, All }
    enum PartType { Connector, Subunit }
    enum ConnectorType { Unknown, PhysicalInternal, PhysicalExternal, SoftwareIo, SoftwareFixed, Network }

    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    class MMDeviceEnumerator;

    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator
    {
        [PreserveSig] int EnumAudioEndpoints(EDataFlow dataFlow, uint stateMask, out IMMDeviceCollection devices);
    }

    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceCollection
    {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int Item(uint index, out IMMDevice device);
    }

    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice
    {
        [PreserveSig] int Activate(ref Guid iid, uint clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object obj);
        [PreserveSig] int OpenPropertyStore(uint access, out IPropertyStore store);
        [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetState(out uint state);
    }

    [ComImport, Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore
    {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int GetAt(uint index, out PropertyKey key);
        [PreserveSig] int GetValue(ref PropertyKey key, out PropVariant value);
    }

    [ComImport, Guid("2A07407E-6497-4A18-9787-32F79BD0D98F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDeviceTopology
    {
        [PreserveSig] int GetConnectorCount(out uint count);
        [PreserveSig] int GetConnector(uint index, out IConnector connector);
        [PreserveSig] int GetSubunitCount(out uint count);
        [PreserveSig] int GetSubunit(uint index, [MarshalAs(UnmanagedType.IUnknown)] out object subunit);
    }

    [ComImport, Guid("9c2c4058-23f5-41de-877a-df3af236a09e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IConnector
    {
        [PreserveSig] int GetConnectorType(out ConnectorType type);
        [PreserveSig] int GetDataFlow(out int flow);
        [PreserveSig] int ConnectTo(IConnector other);
        [PreserveSig] int Disconnect();
        [PreserveSig] int IsConnected(out bool connected);
        [PreserveSig] int GetConnectedTo(out IConnector other);
    }

    [ComImport, Guid("AE2DE0E4-5BCA-4F2D-AA46-5D13F8FDB3A9"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPart
    {
        [PreserveSig] int GetName([MarshalAs(UnmanagedType.LPWStr)] out string name);
        [PreserveSig] int GetLocalId(out uint id);
        [PreserveSig] int GetGlobalId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetPartType(out PartType type);
        [PreserveSig] int GetSubType(out Guid subType);
        [PreserveSig] int GetControlInterfaceCount(out uint count);
        [PreserveSig] int GetControlInterface(uint index, out IntPtr control);
        [PreserveSig] int EnumPartsIncoming(out IPartsList parts);
        [PreserveSig] int EnumPartsOutgoing(out IPartsList parts);
        [PreserveSig] int GetTopologyObject(out IntPtr topology);
        [PreserveSig] int Activate(uint clsContext, ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object obj);
    }

    [ComImport, Guid("6DAA848C-5EB0-45CC-AEA5-998A2CDA1FFB"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPartsList
    {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int GetPart(uint index, out IPart part);
    }

    [ComImport, Guid("7FB7B48F-531D-44A2-BCB3-5AD5A134B3DC"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IAudioVolumeLevel
    {
        // IPerChannelDbLevel
        [PreserveSig] int GetChannelCount(out uint channels);
        [PreserveSig] int GetLevelRange(uint channel, out float min, out float max, out float step);
        [PreserveSig] int GetLevel(uint channel, out float db);
        [PreserveSig] int SetLevel(uint channel, float db, ref Guid context);
        [PreserveSig] int SetLevelUniform(float db, ref Guid context);
        [PreserveSig] int SetLevelAllChannels(float[] dbs, uint count, ref Guid context);
    }

    [ComImport, Guid("DF45AEEA-B74A-4B6B-AFAD-2366B6AA012E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IAudioMute
    {
        [PreserveSig] int SetMute(bool mute, ref Guid context);
        [PreserveSig] int GetMute(out bool mute);
    }
}
