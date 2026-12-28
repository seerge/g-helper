using System.Globalization;
using HidSharp;

namespace GHelper.USB;

// UX7602BZ KBLED2: send volatile RGB frames, then return control to the saved steady color.
internal sealed class KeyboardBreath : IDisposable
{
    static readonly string profile = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "Packages", "B9ECED6F.ASUSPCAssistant_qmba6cd70vzyy", "LocalState", "Settings", "KBLED2Settings.ini");
    readonly HidStream stream;
    readonly Color color;
    readonly DateTime stamp;
    readonly byte[] frame = new byte[64];
    bool started;

    internal static int HalfTime(int speed) => speed switch { 0 => 2000, 2 => 500, _ => 1000 };
    internal static double Gain(double t) => (1 - Math.Cos(Math.PI * Math.Clamp(t,0,1))) / 2;

    internal static KeyboardBreath? Open()
    {
        if (!AppConfig.ContainsModel("UX7602BZ") || AppConfig.Get("aura_mode",0)!=0 ||
            !File.Exists(profile)) return null;
        var when = File.GetLastWriteTimeUtc(profile);
        var cfg = File.ReadAllLines(profile);
        if (!cfg.Contains("CurrentMode=1") || !cfg.Contains("RGBLightState=1")) return null;
        var hex = cfg.FirstOrDefault(x => x.StartsWith("LightSetSolidColor=#"))?.Split('#').Last();
        if (hex?.Length!=8 || !int.TryParse(hex, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out var argb)) return null;
        var d = AsusHid.FindDevices(0x5c, new int[]{0x8854})?.FirstOrDefault(x => x.GetMaxFeatureReportLength()==64);
        return d == null ? null : new KeyboardBreath(d.Open(), Color.FromArgb(argb), when);
    }
    KeyboardBreath(HidStream s, Color c, DateTime when) { stream=s; color=c; stamp=when; }
    internal bool Changed => File.GetLastWriteTimeUtc(profile)!=stamp || AppConfig.Get("aura_mode",0)!=0;
    internal void Paint(double gain)
    {
        lock (AsusHid.hidLock)
        {
            if (!started)
            {
                frame[0]=0x5c; frame[1]=0xa2;
                stream.SetFeature(frame);
                started=true;
            }
            byte r=(byte)Math.Round(color.R*gain), g=(byte)Math.Round(color.G*gain), b=(byte)Math.Round(color.B*gain);
            frame[3]=1; frame[4]=1;
            for(int offset=0;offset<168;offset+=16)
            {
                frame[6]=(byte)offset;
                frame[7]=(byte)Math.Min(16,168-offset);
                Array.Clear(frame,9,55);
                for(int j=0;j<frame[7];j++)
                {
                    int k=9+j*3;
                    frame[k]=r; frame[k+1]=g; frame[k+2]=b;
                }
                stream.SetFeature(frame);
            }
        }
    }
    public void Dispose()
    {
        try
        {
            if (!started || Changed) return;
            lock (AsusHid.hidLock)
            {
                Array.Clear(frame);
                frame[0]=0x5c; frame[1]=0xa0;
                frame[4]=color.R; frame[5]=color.G; frame[6]=color.B;
                stream.SetFeature(frame);
                frame[1]=0xa5; stream.SetFeature(frame);
            }
        }
        finally { stream.Dispose(); }
    }
}
