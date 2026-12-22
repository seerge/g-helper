using GHelper.Helpers;
using GHelper.USB;
using Microsoft.Win32;

namespace GHelper.Input
{
    /// <summary>
    /// When Asus Optimization is running it handles backlight keys itself, stepping from its own saved level.
    /// It never sees levels set by G-Helper, so a level calculated here can differ from what is really on the keyboard,
    /// and then gets applied on the next charger plug / unplug. So read back what Asus Optimization has applied instead.
    /// </summary>
    public static class BacklightSync
    {
        const string OptimizationKey = @"SOFTWARE\ASUS\ASUS System Control Interface\AsusOptimization\ASUS Keyboard Hotkeys";
        const int MaxLevel = 3;

        static readonly Func<int>[] sources = [
            () => Validate(Program.acpi.GetKeyboardBrightness()),
            () => ReadOptimization("KeybdLightLevel"),
            () => ReadOptimization("HidKeybdLightLevel"),
        ];

        // Not every model reports its level in the same place, so a source is used only after a key press was seen changing it
        static int source = AppConfig.Get("backlight_source");
        static int[] samples = [-1, -1, -1];

        static readonly object sync = new();
        static readonly System.Timers.Timer timer = new(400) { AutoReset = false };

        static string? pendingConfig = null;
        static int pendingDelta = 0;

        static BacklightSync()
        {
            timer.Elapsed += (_, _) => ReadBack();
        }

        static int Validate(int level) => level >= 0 && level <= MaxLevel ? level : -1;

        static int ReadOptimization(string name)
        {
            try
            {
                using var key = Registry.LocalMachine.OpenSubKey(OptimizationKey);
                return key?.GetValue(name) is int value && (value & 0x80) != 0 ? Validate(value & 0x7F) : -1;
            }
            catch
            {
                return -1;
            }
        }

        // Asus Optimization is about to apply (or just applied) a new level
        public static void KeyPressed(string config, int delta)
        {
            lock (sync)
            {
                pendingConfig = config;
                pendingDelta = delta;
                timer.Stop();
                timer.Start();
            }
        }

        // G-Helper sets the level itself, which must not be mistaken for a key press result
        public static void Write(Action write)
        {
            lock (sync)
            {
                pendingConfig = null;
                write();
                samples = ReadSources();
            }
        }

        static int[] ReadSources() => sources.Select(read => read()).ToArray();

        static int ReadLevel()
        {
            int[] levels = ReadSources();

            if (source < 0 || source >= sources.Length)
            {
                source = Enumerable.Range(0, levels.Length).FirstOrDefault(i => levels[i] >= 0 && samples[i] >= 0 && levels[i] != samples[i], -1);
                if (source >= 0) AppConfig.Set("backlight_source", source);
            }

            samples = levels;
            return source < 0 ? -1 : levels[source];
        }

        static void ReadBack()
        {
            int level, delta;

            lock (sync)
            {
                if (pendingConfig is null) return;

                int stored = AppConfig.Get(pendingConfig);
                level = ReadLevel();

                if (level < 0) level = stored;
                else if (level != stored) AppConfig.Set(pendingConfig, level);

                Logger.WriteLine($"Backlight Key = {level} ({pendingConfig})" + (level != stored ? $" instead of {stored}" : ""));

                delta = pendingDelta;
                pendingConfig = null;
            }

            InputDispatcher.VisualiseBacklight(level, delta);
        }
    }
}
