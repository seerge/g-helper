using System.Net.NetworkInformation;

namespace GHelper.Overlay;

internal sealed class WifiMeter
{
    private readonly Dictionary<string, (long rx, long tx, long time)> previous = new();
    private readonly object gate = new();

    public void Reset()
    {
        lock (gate) previous.Clear();
    }

    public (string down, string up) Read()
    {
        lock (gate)
        {
            var next = new Dictionary<string, (long rx, long tx, long time)>();
            double down = 0, up = 0;
            bool ready = false;
            try
            {
                foreach (var adapter in NetworkInterface.GetAllNetworkInterfaces())
                {
                    if (adapter.NetworkInterfaceType != NetworkInterfaceType.Wireless80211 ||
                        adapter.OperationalStatus != OperationalStatus.Up) continue;

                    // Windows can report NDIS filter interfaces as Up with the same
                    // octet counters as the Wi-Fi adapter. Only count IP endpoints.
                    if (adapter.GetIPProperties().UnicastAddresses.Count == 0) continue;

                    var stats = adapter.GetIPStatistics();
                    long now = Environment.TickCount64;
                    long rx = stats.BytesReceived, tx = stats.BytesSent;
                    next[adapter.Id] = (rx, tx, now);
                    if (!previous.TryGetValue(adapter.Id, out var last)) continue;
                    long elapsed = now - last.time;
                    if (elapsed <= 0 || elapsed > 5000 || rx < last.rx || tx < last.tx) continue;
                    down += (rx - last.rx) * 1000.0 / elapsed;
                    up += (tx - last.tx) * 1000.0 / elapsed;
                    ready = true;
                }
            }
            catch (NetworkInformationException)
            {
                previous.Clear();
                return ("Wi-Fi", "—");
            }
            previous.Clear();
            foreach (var pair in next) previous.Add(pair.Key, pair.Value);
            return ready ? ("↓ " + Format(down), "↑ " + Format(up)) : ("Wi-Fi", "—");
        }
    }

    private static string Format(double rate) => rate switch
    {
        < 1000 => $"{rate:0} B/s",
        < 999995 => $"{rate / 1000:0.00} KB/s",
        < 999995000 => $"{rate / 1000000:0.00} MB/s",
        _ => $"{rate / 1000000000:0.00} GB/s"
    };
}
