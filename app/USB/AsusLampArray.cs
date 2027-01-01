using GHelper.Helpers;
using HidSharp;
using HidSharp.Reports;
using System.Drawing;

namespace GHelper.USB;

public static class AsusLampArray
{
    const byte FLAG_COMPLETE = 0x01;
    const int MULTI_MAX = 8;
    const byte PURPOSE_CONTROL = 0x01;

    struct Lamp { public int Zone; public double T; public int X, Y, Binding, Purpose; }

    static HidDevice? device;
    static HidStream? stream;
    static byte ridBase;
    static int featLen;
    static volatile bool probed;
    static bool probing;
    static bool failLogged;
    // A failed write or a mode refresh can require a new handshake while we still owe a reset.
    enum ControlState { Idle, NeedsControl, Controlled, Released }
    static ControlState state;
    static bool startupRefreshPending = true;

    static Lamp[] lamps = Array.Empty<Lamp>();

    static byte RidAttr => (byte)(ridBase + 0x01);
    static byte RidRequest => (byte)(ridBase + 0x02);
    static byte RidResponse => (byte)(ridBase + 0x03);
    static byte RidMulti => (byte)(ridBase + 0x04);
    static byte RidControl => (byte)(ridBase + 0x06);

    public static bool Available
    {
        get
        {
            if (probed) return device != null;
            if (!AppConfig.IsLampArray()) { probed = true; return false; }
            if (!probing)
            {
                probing = true;
                Task.Run(Probe);
            }
            return false;
        }
    }

    public static bool Probing => probing && !probed;

    static void Probe()
    {
        device = FindDevice();
        if (device != null && Reopen())
        {
            featLen = device.GetMaxFeatureReportLength();
            ReadLamps(ReadLampCount());
        }

        if (lamps.Length == 0)
        {
            stream?.Dispose();
            stream = null;
            device = null;
            Logger.WriteLine("LampArray: not available");
        }
        else
        {
            Logger.WriteLine($"LampArray: rid=0x{ridBase:X2} feat={featLen} lamps={lamps.Length}");
        }

        probed = true;
        Aura.ApplyAura();
    }

    public static void RefreshCustomOnStartup()
    {
        // Static colors have no refresh loop. Reapply once after the initial display and keyboard setup.
        lock (AsusHid.hidLock)
        {
            if (!startupRefreshPending) return;
            startupRefreshPending = false;
            if (state is ControlState.Idle or ControlState.Released || !Aura.CanRefreshCustomLamps) return;
            Logger.WriteLine("LampArray: reapplying Custom after startup");
            state = ControlState.NeedsControl;
            Aura.CustomRGB.ApplyKeys();
        }
    }

    static bool Reopen()
    {
        if (stream != null) return true;
        try
        {
            stream = device!.Open();
            failLogged = false;
            return true;
        }
        catch (Exception ex)
        {
            if (!failLogged) Logger.WriteLine($"LampArray: open failed {ex.Message}");
            failLogged = true;
            return false;
        }
    }

    static HidDevice? FindDevice()
    {
        foreach (byte b in new byte[] { 0x00, 0x40 })
            foreach (var device in AsusHid.FindDevices((byte)(b + 0x04), AsusHid.MAIN_AURA_PIDS))
                if (device.GetReportDescriptor().TryGetReport(ReportType.Feature, (byte)(b + 0x06), out _))
                {
                    ridBase = b;
                    return device;
                }
        return null;
    }

    static int ReadLampCount()
    {
        try
        {
            byte[] attr = new byte[featLen];
            attr[0] = RidAttr;
            lock (AsusHid.hidLock) stream!.GetFeature(attr);
            int count = attr[1] | (attr[2] << 8);
            if (count > 0 && count <= 512) return count;
        }
        catch (Exception ex) { Logger.WriteLine($"LampArray: attr read error {ex.Message}"); }
        return 0;
    }

    static void ReadLamps(int count)
    {
        var xs = new int[count];
        var ys = new int[count];
        var bindings = new int[count];
        var keyboard = new bool[count];
        var purposes = new int[count];
        int keyMin = int.MaxValue, keyMax = int.MinValue, barMin = int.MaxValue, barMax = int.MinValue;
        for (int i = 0; i < count; i++)
        {
            try
            {
                byte[] req = new byte[featLen];
                req[0] = RidRequest; req[1] = (byte)i; req[2] = (byte)(i >> 8);
                byte[] resp = new byte[featLen];
                resp[0] = RidResponse;
                lock (AsusHid.hidLock)
                {
                    stream!.SetFeature(req);
                    stream.GetFeature(resp);
                }
                xs[i] = BitConverter.ToInt32(resp, 3);
                ys[i] = BitConverter.ToInt32(resp, 7);
                purposes[i] = (int)BitConverter.ToUInt32(resp, 19);
                keyboard[i] = (purposes[i] & PURPOSE_CONTROL) != 0;
                bindings[i] = resp[28];
                //Logger.WriteLine($"LampArray lamp {i}: X={xs[i]} Y={ys[i]} Z={BitConverter.ToInt32(resp, 11)} purpose=0x{BitConverter.ToUInt32(resp, 19):X} binding=0x{bindings[i]:X2}");
            }
            catch { }
            if (keyboard[i]) { keyMin = Math.Min(keyMin, xs[i]); keyMax = Math.Max(keyMax, xs[i]); }
            else { barMin = Math.Min(barMin, xs[i]); barMax = Math.Max(barMax, xs[i]); }
        }

        lamps = new Lamp[count];
        for (int i = 0; i < count; i++)
        {
            int min = keyboard[i] ? keyMin : barMin;
            int span = Math.Max(1, (keyboard[i] ? keyMax : barMax) - min);
            lamps[i] = new Lamp { Zone = keyboard[i] ? 0 : 4, T = (xs[i] - min) / (double)span, X = xs[i], Y = ys[i], Binding = bindings[i], Purpose = purposes[i] };
        }
    }

    static void Send(byte[] data)
    {
        var s = stream;
        if (s == null) return;
        byte[] buf = new byte[featLen];
        Array.Copy(data, buf, Math.Min(data.Length, featLen));
        try
        {
            lock (AsusHid.hidLock) s.SetFeature(buf);
        }
        catch (Exception ex)
        {
            Logger.WriteLine($"LampArray: write error {ex.Message}");
            stream = null;
            state = ControlState.NeedsControl;
            s.Dispose();
        }
    }

    static void Control()
    {
        state = ControlState.NeedsControl;
        AsusHid.SetFeatureAura(new byte[] { AsusHid.AURA_ID, 0xC0, 0x03, 0x01 });
        Send(new byte[] { RidControl, 0x01 });
        Send(new byte[] { RidControl, 0x00 });
        Aura.ApplyPower();
        if (stream != null) state = ControlState.Controlled;
    }

    public static void SetMode(AuraMode mode)
    {
        if (!Available) return;
        bool streaming = mode is AuraMode.HEATMAP or AuraMode.AMBIENT or AuraMode.GRADIENT
            or AuraMode.ZONETEST or AuraMode.AUDIO or AuraMode.AUDIOPULSE or AuraMode.CUSTOM;
        lock (AsusHid.hidLock)
        {
            if (state == ControlState.Released) return;
            if (!streaming) Reset();
            else if (state == ControlState.Controlled) state = ControlState.NeedsControl;
        }
    }

    static void Reset()
    {
        // Send drops the stream on failure. Retry once on a fresh handle.
        for (int attempt = 0; attempt < 2; attempt++)
        {
            if (!Reopen()) continue;
            Send(new byte[] { RidControl, 0x01 });
            if (stream != null) break;
        }
        AsusHid.SetFeatureAura(new byte[] { AsusHid.AURA_ID, 0xC0, 0x04, 0x01, 0x01 });
        state = stream == null ? ControlState.NeedsControl : ControlState.Idle;
    }

    public static void Release()
    {
        lock (AsusHid.hidLock)
        {
            if (state is ControlState.Controlled or ControlState.NeedsControl)
            {
                Logger.WriteLine("LampArray: releasing control on exit");
                Reset();
            }
            state = ControlState.Released;
        }
    }

    static Color Blend(Color[] zones, int off, double t)
    {
        double f = Math.Clamp(t, 0, 1) * 3;
        int a = (int)f;
        return ColorUtils.GetWeightedAverage(zones[off + a], zones[off + Math.Min(3, a + 1)], (float)(f - a));
    }

    public static void SetColor(Color c)
    {
        SetColors(Enumerable.Repeat(c, 8).ToArray());
    }

    // zones: 8-zone g-helper colors (0-3 keyboard left->right, 4-7 lightbar left->right)
    public static void SetColors(Color[] zones)
    {
        if (!Available || zones.Length < 8) return;

        var arr = new Color[lamps.Length];
        for (int i = 0; i < lamps.Length; i++)
            arr[i] = Blend(zones, lamps[i].Zone, lamps[i].T);
        SetLamps(arr);
    }

    public static void SetLamps(Color[] colors)
    {
        // Keep the control handshake and all reports of a per-key frame together.
        lock (AsusHid.hidLock)
        {
            if (state == ControlState.Released || !Available || !Reopen()) return;
            if (state != ControlState.Controlled) Control();
            SendMulti(colors);
        }
    }

    public static int LampCount => lamps.Length;

    public static (int X, int Y, int Usage, int Purpose)[] Lamps() => lamps.Select(l => (l.X, l.Y, l.Binding, l.Purpose)).ToArray();

    static void SendMulti(Color[] arr)
    {
        for (int start = 0; start < arr.Length; start += MULTI_MAX)
        {
            int n = Math.Min(MULTI_MAX, arr.Length - start);

            byte[] report = new byte[3 + MULTI_MAX * 2 + MULTI_MAX * 4];
            report[0] = RidMulti;
            report[1] = (byte)n;
            report[2] = start + n >= arr.Length ? FLAG_COMPLETE : (byte)0;
            int idOff = 3, colOff = 3 + MULTI_MAX * 2;
            for (int i = 0; i < n; i++)
            {
                int lamp = start + i;
                report[idOff + i * 2] = (byte)(lamp & 0xFF);
                report[idOff + i * 2 + 1] = (byte)(lamp >> 8);
                Color c = arr[lamp];
                report[colOff + i * 4] = c.R;
                report[colOff + i * 4 + 1] = c.G;
                report[colOff + i * 4 + 2] = c.B;
                report[colOff + i * 4 + 3] = 0xFF;
            }
            Send(report);
        }
    }
}
