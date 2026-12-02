using GHelper.Helpers;
using System.Diagnostics;
using System.IO.Compression;
using System.Net.Http;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;

namespace GHelper.AutoUpdate
{
    public class AutoUpdateControl
    {

        SettingsForm settings;

        public string versionUrl = "https://github.com/seerge/g-helper/releases";
        public bool update = false;

        static long lastUpdate;
        static int installing;

        public AutoUpdateControl(SettingsForm settingsForm)
        {
            settings = settingsForm;
            var appVersion = new Version(Assembly.GetExecutingAssembly().GetName().Version.ToString());
            settings.SetVersionLabel(Properties.Strings.VersionLabel + $": {appVersion.Major}.{appVersion.Minor}.{appVersion.Build}");
        }

        public void CheckForUpdates()
        {
            // Run update once per 12 hours
            if (Math.Abs(DateTimeOffset.Now.ToUnixTimeSeconds() - lastUpdate) < 43200) return;
            lastUpdate = DateTimeOffset.Now.ToUnixTimeSeconds();

            Task.Run(async () =>
            {
                await Task.Delay(TimeSpan.FromSeconds(1));
                CheckForUpdatesAsync();
            });
        }

        public void Update()
        {
            if (update)
            {
                Task.Run(() =>
                {
                    CheckForUpdatesAsync(true);
                });
            } else
            {
                Task.Run(() => CheckForUpdatesAsync(manual: true));
            }
        }

        static Version? TagVersion(JsonElement release) =>
            Version.TryParse(release.GetProperty("tag_name").ToString().TrimStart('v'), out var v) ? new Version(v.Major, v.Minor, Math.Max(v.Build, 0), Math.Max(v.Revision, 0)) : null;

        async void CheckForUpdatesAsync(bool force = false, bool manual = false)
        {

            if (AppConfig.Is("skip_updates")) return;

            try
            {

                using (var httpClient = new HttpClient())
                {
                    httpClient.DefaultRequestHeaders.Add("User-Agent", "G-Helper App");
                    var json = await httpClient.GetStringAsync("https://api.github.com/repos/seerge/g-helper/releases/latest");
                    var config = JsonSerializer.Deserialize<JsonElement>(json);
                    var gitVersion = TagVersion(config);
                    var appVersion = new Version(Assembly.GetExecutingAssembly().GetName().Version.ToString());

                    // A build newer than the latest stable release follows pre-releases
                    if (gitVersion is not null && appVersion > gitVersion)
                    {
                        var newest = JsonSerializer.Deserialize<JsonElement>(await httpClient.GetStringAsync("https://api.github.com/repos/seerge/g-helper/releases?per_page=1"));
                        if (newest.GetArrayLength() > 0 && TagVersion(newest[0]) is Version newestVersion && newestVersion > gitVersion)
                        {
                            config = newest[0];
                            gitVersion = newestVersion;
                        }
                    }

                    var tag = config.GetProperty("tag_name").ToString().TrimStart('v');
                    var zip = config.GetProperty("assets").EnumerateArray().FirstOrDefault(asset => asset.GetProperty("name").ToString() == "GHelper.zip");

                    if (gitVersion is not null && gitVersion > appVersion && zip.ValueKind == JsonValueKind.Object)
                    {
                        versionUrl = zip.GetProperty("browser_download_url").ToString();
                        var digest = zip.TryGetProperty("digest", out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() : null;
                        update = true;
                        settings.SetVersionLabel(Properties.Strings.DownloadUpdate + $": {appVersion.Major}.{appVersion.Minor}.{appVersion.Build} → {tag}", true);

                        string[] args = Environment.GetCommandLineArgs();
                        if (force || args.Length > 1 && args[1] == "autoupdate")
                        {
                            AutoUpdate(versionUrl, digest);
                            return;
                        }

                        if (!config.GetProperty("prerelease").GetBoolean() && AppConfig.GetString("skip_version") != tag)
                        {
                            DialogResult dialogResult = settings.ShowMessage(Properties.Strings.DownloadUpdate + ": G-Helper " + tag + "?", "Update", MessageBoxButtons.YesNo);
                            if (dialogResult == DialogResult.Yes)
                                AutoUpdate(versionUrl, digest);
                            else
                                AppConfig.Set("skip_version", tag);
                        }

                    }
                    else
                    {
                        Logger.WriteLine($"Latest version {appVersion}");
                        if (manual) settings.SetVersionLabel(Properties.Strings.VersionLabel + $": {appVersion.Major}.{appVersion.Minor}.{appVersion.Build} - {Properties.Strings.NoNewUpdates}");
                    }

                }
            }
            catch (Exception ex)
            {
                Logger.WriteLine("Failed to check for updates:" + ex.Message);
            }

        }

        async void AutoUpdate(string requestUri, string? digest)
        {
            if (Interlocked.Exchange(ref installing, 1) == 1) return;

            string target = Application.ExecutablePath;
            string newFile = target + ".new";
            string oldFile = target + ".old";

            try
            {
                byte[] zip;
                using (HttpClient client = new HttpClient())
                {
                    client.DefaultRequestHeaders.Add("User-Agent", "G-Helper App");
                    Logger.WriteLine(requestUri);
                    zip = await client.GetByteArrayAsync(requestUri);
                }

                string hash = "sha256:" + Convert.ToHexString(SHA256.HashData(zip));
                if (digest is not null && digest.StartsWith("sha256:", StringComparison.OrdinalIgnoreCase) && !hash.Equals(digest, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("Checksum mismatch " + hash);

                using (var archive = new ZipArchive(new MemoryStream(zip)))
                {
                    var entry = archive.GetEntry("GHelper.exe") ?? throw new InvalidDataException("GHelper.exe missing in " + requestUri);
                    entry.ExtractToFile(newFile, true);
                }

                // Keep the swap last: the old process may still load code from its own path
                File.Delete(oldFile);
                Retry(() => File.Move(target, oldFile));

                try
                {
                    Retry(() => File.Move(newFile, target));
                    Process.Start(new ProcessStartInfo(target) { WorkingDirectory = Path.GetDirectoryName(target) });
                }
                catch
                {
                    Retry(() => File.Move(oldFile, target, true));
                    throw;
                }

                Application.Exit();
            }
            catch (Exception ex)
            {
                Volatile.Write(ref installing, 0);
                try { File.Delete(newFile); } catch { }

                if (ex is UnauthorizedAccessException && !ProcessHelper.IsUserAdministrator())
                {
                    Logger.WriteLine("Update needs admin rights: " + ex.Message);
                    ProcessHelper.RunAsAdmin("autoupdate");
                    return;
                }

                Logger.WriteLine("Update failed: " + ex);
                try { settings.ShowMessage("Update failed: " + ex.Message, "Update"); } catch { }
            }
        }

        // Antivirus may briefly lock a freshly written file
        static void Retry(Action action)
        {
            for (int attempt = 1; ; attempt++)
            {
                try
                {
                    action();
                    return;
                }
                catch (Exception ex) when (ex is IOException or UnauthorizedAccessException && attempt < 5)
                {
                    Thread.Sleep(200);
                }
            }
        }

    }
}
