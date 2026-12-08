using GHelper.Properties;
using System.Management;

namespace GHelper.Gpu;

internal static class Px13VramAllocation
{
    private const string PendingKey = "px13_vram_pending";
    private static readonly Lazy<string?> bootTime = new(ReadBootTime);

    private static bool pendingLoaded;
    private static int? pending;

    internal static bool IsPx13 => AppConfig.ContainsModel("HN7306");

    internal static string FormatOption(int option, int unitMb) =>
        option == 0 ? Strings.VramNormal : string.Format(Strings.VramDedicated, option * unitMb / 1024d);

    internal static int GetSelection(int[] options, int current)
    {
        if (!pendingLoaded)
        {
            pending = LoadPending();
            pendingLoaded = true;
        }

        return pending is int value && options.Contains(value) ? value : current;
    }

    internal static bool TrySet(int option, out bool restartRequired)
    {
        restartRequired = false;
        if (!IsPx13) return false;

        int[] options = Program.acpi.GetVramOptions(out _, out int current);
        if (!options.Contains(option) || !Program.acpi.SetVramMem(option)) return false;

        // PX13 firmware keeps reporting the active allocation until the next boot.
        restartRequired = option != current;
        pending = restartRequired ? option : null;
        pendingLoaded = true;

        if (restartRequired && bootTime.Value is string boot)
        {
            AppConfig.Set(PendingKey, $"{boot}|{option}");
            AppConfig.SaveNow();
        }
        else if (AppConfig.Exists(PendingKey))
        {
            AppConfig.Remove(PendingKey);
            AppConfig.SaveNow();
        }

        return true;
    }

    private static int? LoadPending()
    {
        string? entry = AppConfig.GetString(PendingKey);
        if (entry is null) return null;

        string[] parts = entry.Split('|', 2);
        if (parts.Length == 2 && parts[0] == bootTime.Value && int.TryParse(parts[1], out int option))
            return option;

        AppConfig.Remove(PendingKey);
        return null;
    }

    private static string? ReadBootTime()
    {
        try
        {
            using var searcher = new ManagementObjectSearcher("SELECT LastBootUpTime FROM Win32_OperatingSystem");
            using var results = searcher.Get();
            foreach (ManagementObject os in results)
            {
                using (os) return os["LastBootUpTime"] as string;
            }
        }
        catch (Exception ex)
        {
            Logger.WriteLine($"VRAM boot time: {ex.Message}");
        }

        return null;
    }
}
