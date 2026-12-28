using GHelper.USB;
using System.Runtime.InteropServices;

namespace GHelper.Input
{
    public static class AmbientLight
    {
        [ComImport, Guid("77A1C827-FCD2-4689-8915-9D613CC5FA3E")]
        private class SensorManager { }

        // parameterless methods are unused vtable slot placeholders

        [ComImport, Guid("BD77DB67-45A8-42DC-8D00-6DCF15F8377A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface ISensorManager
        {
            void GetSensorsByCategory();
            ISensorCollection GetSensorsByType(ref Guid sensorType);
        }

        [ComImport, Guid("23571E11-E545-4DD8-A337-B89BF44B10DF"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface ISensorCollection
        {
            ISensor GetAt(uint index);
            uint GetCount();
        }

        [ComImport, Guid("5FA08F80-2657-458E-AF75-46F73FA6AC5C"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface ISensor
        {
            void GetID();
            void GetCategory();
            void GetType();
            [return: MarshalAs(UnmanagedType.BStr)] string GetFriendlyName();
            void GetProperty();
            void GetProperties();
            void GetSupportedDataFields();
            void SetProperties();
            void SupportsDataField();
            void GetState();
            ISensorDataReport GetData();
        }

        [ComImport, Guid("0AB9DF9B-C4B5-4796-8898-0470706A2E1D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface ISensorDataReport
        {
            void GetTimestamp();
            void GetSensorValue(ref PropertyKey key, out PropVariant value);
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct PropertyKey
        {
            public Guid fmtid;
            public uint pid;
        }

        [StructLayout(LayoutKind.Explicit, Size = 24)]
        private struct PropVariant
        {
            [FieldOffset(0)] public ushort vt;
            [FieldOffset(8)] public float fltVal;
        }

        static Guid typeAmbientLight = new("97F115C8-599A-4153-8894-D2D12899918A");
        static PropertyKey lightLux = new() { fmtid = new("E4C77CE2-DCB7-46E9-8439-4FEC548833A6"), pid = 2 };

        static ISensor? sensor;
        static System.Timers.Timer timer = new System.Timers.Timer(1000);
        internal static decimal Threshold => Math.Clamp(AppConfig.Get("backlight_ambient_millilux",
            Math.Clamp(AppConfig.Get("backlight_ambient_lux", 10), 1, 10000) * 1000), 1, 10000000) / 1000m;
        internal static volatile float Reading = -1;
        private static volatile bool preview;
        private static readonly object sampling = new();
        private static volatile bool enabled;
        private static volatile bool blockLight;
        internal static int Filter(int requested) => enabled && blockLight ? 0 : requested;
        internal static void Preview(bool show)
        {
            preview = show;
            timer.Enabled = enabled || preview;
        }
        static int lastLevel = -1;
        static int pendingLevel = -1;
        internal static bool SwitchOnly => AppConfig.Is("backlight_ambient") && AppConfig.Is("backlight_switch_only");
        static readonly LuxGate gate = new();
        static AmbientLight()
        {
            timer.Elapsed += Timer_Elapsed;
        }

        public static bool IsSupported()
        {
            try
            {
                return ((ISensorManager)new SensorManager()).GetSensorsByType(ref typeAmbientLight).GetCount() > 0;
            }
            catch
            {
                return false;
            }
        }

        public static void Init()
        {
            lock (sampling)
            {
                enabled = AppConfig.Is("backlight_ambient") && IsSupported();
                gate.On=false;
                blockLight=false;
                timer.Interval=SwitchOnly || !enabled ? 1000 : 2000;
                Reset();
                timer.Enabled=enabled || preview;
            }
        }

        public static void Reset()
        {
            lock (sampling) { lastLevel=-1; gate.Count=0; pendingLevel=-1; }
        }

        static float GetLux()
        {
            try
            {
                if (sensor is null)
                {
                    sensor = ((ISensorManager)new SensorManager()).GetSensorsByType(ref typeAmbientLight).GetAt(0);
                    Logger.WriteLine("Ambient light sensor: " + sensor.GetFriendlyName());
                }

                ISensorDataReport data = sensor.GetData();
                data.GetSensorValue(ref lightLux, out PropVariant value);
                Marshal.ReleaseComObject(data);
                return value.vt == 4 ? value.fltVal : -1; // VT_R4
            }
            catch
            {
                sensor = null;
                return -1;
            }
        }

        private static void Timer_Elapsed(object? sender, System.Timers.ElapsedEventArgs e)
        {
            if (!Monitor.TryEnter(sampling)) return;
            try
            {
                if (!enabled && !preview) return;
                float lux = GetLux();
                Reading = float.IsFinite(lux) ? lux : -1;
                if (!enabled) return;
                if (InputDispatcher.lidClose || InputDispatcher.tentMode || !InputDispatcher.backlightActivity || InputDispatcher.IsBacklightIdle()) return;
                int level;
                if (SwitchOnly)
                {
                    gate.Observe(Reading,(float)Threshold);
                    if (Reading < 0 || gate.Count != 0) return;
                    blockLight = !gate.On;
                    level = blockLight ? 0 : InputDispatcher.GetBacklight();
                    if (lastLevel == level) return;
                }
                else
                {
                    if (Reading < 0) return;
                    int threshold = Math.Clamp(AppConfig.Get("backlight_ambient_lux", 10), 1, 400);
                    level = lux < threshold * 15 / 400f ? 3 : lux < threshold / 4f ? 2 : lux < threshold ? 1 : 0;
                    if (level == lastLevel) { pendingLevel = -1; return; }
                    if (level != pendingLevel) { pendingLevel = level; return; }
                    lastLevel = level;
                    pendingLevel = -1;
                    Aura.ApplyBrightness(Math.Min(level, InputDispatcher.GetBacklight()), "Ambient");
                    return;
                }
                Aura.ApplyBrightness(level,"Ambient");
                lastLevel=level;
            }
            finally { Monitor.Exit(sampling); }
        }
    }
}
