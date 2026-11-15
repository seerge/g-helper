using GHelper.Helpers;
using HidSharp;
using System.Runtime.CompilerServices;

namespace GHelper.Peripherals.CoolingPad
{
    /// <summary>
    /// Razer Laptop Cooling Pad (VID 0x1532, PID 0x0F43).
    /// Steuert den Lüfter direkt über HID Feature-Reports (91 Bytes) und umgeht die
    /// nicht-lineare Smart-Fan-Kurve des Pads. RPM-Bereich: 500–3200 in 50er-Schritten.
    /// </summary>
    public class RazerCoolingPad : IPeripheral
    {
        // ── HID-Protokoll-Konstanten (aus dem FanControl-Plugin) ──
        public const ushort Vid = 0x1532;
        public const ushort Pid = 0x0F43;
        private const int ReportLen = 91;
        private const byte ReportId = 0x00;
        public const int MinRpm = 500;
        public const int MaxRpm = 3200;

        // Payload-Offsets (relative to 1-based payload, d.h. buf[1..90])
        private const int Off_ReportCode = 8;
        private const int Off_SubVer     = 9;
        private const int Off_CurveId    = 10;
        private const int Off_RpmL       = 11;
        private const int Off_RpmH       = 12;
        private const int Off_ChkL       = 89;
        private const int Off_ChkH       = 90;

        // Header für den "Auto-Curve"-Modus. Bytes 10/11 (RPM) werden bei jedem Senden überschrieben.
        // 90 Bytes: 12 (Protokoll-Header) + 78 (Null-Padding).
        private static readonly byte[] Header90 = new byte[90]
        {
            0x00, 0x02, 0x00, 0x00, 0x00, 0x03, 0x0D, 0x10, 0x01, 0x02,   // 0..9
            0x36, 0x00,                                                       // 10..11
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,   // 12..21
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,   // 22..31
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,   // 32..41
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,   // 42..51
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,   // 52..61
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,   // 62..71
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,   // 72..81
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,                // 82..89
        };

        public event EventHandler? Disconnect;
        public event EventHandler? RpmChanged;

        private readonly object _lock = new();
        private HidStream? _stream;
        private HidDevice?  _device;
        private string?     _devicePath;

        public bool IsDeviceReady { get; private set; }
        public int  Rpm { get; private set; }

        // Optionaler, vom Detector übergebener DevicePath – wird beim ersten Öffnen bevorzugt.
        private string? _preferredPath;

        public RazerCoolingPad() { }

        public RazerCoolingPad(string preferredPath)
        {
            _preferredPath = preferredPath;
        }

        public string GetDisplayName() => "Razer Cooling Pad";
        public PeripheralType DeviceType() => PeripheralType.CoolingPad;
        public bool HasBattery() => false;
        public int Battery => 0;
        public bool Charging => false;

        public bool CanExport() => false;
        public byte[] Export() => Array.Empty<byte>();
        public bool Import(byte[] blob) => false;

        public override int GetHashCode()
        {
            unchecked
            {
                int hash = 17;
                hash = hash * 31 + Vid;
                hash = hash * 31 + Pid;
                hash = hash * 31 + (_devicePath?.GetHashCode() ?? 0);
                return hash;
            }
        }

        public override bool Equals(object? obj)
        {
            if (obj is RazerCoolingPad other)
                return _devicePath == other._devicePath
                   && _devicePath is not null;
            return false;
        }

        public void SynchronizeDevice()
        {
            // Das Pad hat keinen echten RPM-Sensor. "Synchronisieren" heißt: Stream öffnen (falls noch nicht)
            // und den aktuell befohlenen RPM aus dem Feature-Report auslesen.
            lock (_lock)
            {
                if (_stream is null)
                {
                    TryOpenDevice(_preferredPath);
                }
                if (_stream is not null)
                {
                    try { ReadRpm(); } catch { }
                }
                SetReady();
            }
        }

        public void ReadBattery()
        {
            // Nicht vorhanden – no-op.
        }

        public void Connect()
        {
            lock (_lock)
            {
                if (_stream is not null) return;
                TryOpenDevice(_preferredPath);
                SetReady();
            }
        }

        public void Dispose()
        {
            lock (_lock)
            {
                try { WriteOffPacket(); } catch { }
                _stream?.Dispose();
                _stream  = null;
                _device  = null;
                _devicePath = null;
                IsDeviceReady = false;
            }
        }

        // ── Öffnen/Schließen ──
        private void TryOpenDevice(string? preferredPath = null)
        {
            // Aufruf muss _lock halten
            var candidates = DeviceList.Local.GetHidDevices(Vid, Pid)
                                   .Where(d => d.GetMaxFeatureReportLength() == ReportLen)
                                   .ToList();

            var dev = preferredPath is not null
                ? candidates.FirstOrDefault(d => d.DevicePath == preferredPath)
                : candidates.FirstOrDefault();

            if (dev is null) return;

            try
            {
                var config = new OpenConfiguration();
                config.SetOption(OpenOption.Exclusive, false);
                var s = dev.Open(config);

                _device     = dev;
                _stream     = s;
                _devicePath = dev.DevicePath;
                Logger.WriteLine("[RazerCoolingPad] device opened: " + _devicePath);
            }
            catch (Exception ex)
            {
                Logger.WriteLine("[RazerCoolingPad] failed to open device stream (" + ex.Message + "); will retry on next event");
            }
        }

        private void SetReady()
        {
            IsDeviceReady = _stream is not null;
        }

        // ── RPM-Steuerung ──
        public int GetRpm()
        {
            lock (_lock)
            {
                try { return ReadRpm(); }
                catch { return 0; }
            }
        }

        private int ReadRpm()
        {
            if (_stream is null) return 0;
            byte[] r = new byte[ReportLen];
            r[0] = ReportId;
            _stream.GetFeature(r);
            int raw = r[Off_RpmL] | (r[Off_RpmH] << 8);
            return raw * 50;
        }

        public bool SetRpm(int rpm)
        {
            lock (_lock)
            {
                if (_stream is null)
                {
                    // Falls das Pad kurz getrennt wurde, Stream neu öffnen.
                    TryOpenDevice(_preferredPath ?? _devicePath);
                    if (_stream is null) return false;
                }

                rpm = Math.Clamp(rpm, MinRpm, MaxRpm);
                int raw = (int)Math.Round(rpm / 50.0);

                byte[] buf = new byte[ReportLen];
                buf[0] = ReportId;
                Buffer.BlockCopy(Header90, 0, buf, 1, 90);

                buf[Off_ReportCode] = 0x01;
                buf[Off_SubVer]     = 0x01;
                buf[Off_CurveId]    = 0x05;
                buf[Off_RpmL]       = (byte)(raw & 0xFF);
                buf[Off_RpmH]       = (byte)(raw >> 8);
                buf[Off_ChkL]       = (byte)(buf[Off_RpmL] ^ 0x0B);
                buf[Off_ChkH]       = 0x00;

                try
                {
                    _stream.SetFeature(buf);
                    int prev = Rpm;
                    Rpm = raw * 50;
                    if (prev != Rpm) RpmChanged?.Invoke(this, EventArgs.Empty);
                    return true;
                }
                catch (Exception ex)
                {
                    Logger.WriteLine("[RazerCoolingPad] SetFeature failed: " + ex.Message);
                    return false;
                }
            }
        }

        public void SetOff()
        {
            lock (_lock)
            {
                try { WriteOffPacket(); Rpm = 0; }
                catch { /* best effort */ }
            }
        }

        // Lock-freie Variante – Aufrufende muss _lock halten.
        private void WriteOffPacket()
        {
            if (_stream is null) return;
            byte[] buf = new byte[ReportLen];
            buf[0] = ReportId;
            Buffer.BlockCopy(Header90, 0, buf, 1, 90);

            buf[Off_ReportCode] = 0x10;
            buf[Off_SubVer]     = 0x00;
            buf[Off_CurveId]    = 0x06;
            buf[Off_RpmL]       = 0x00;
            buf[Off_RpmH]       = 0x00;
            buf[Off_ChkL]       = 0x18;
            buf[Off_ChkH]       = 0x00;

            _stream.SetFeature(buf);
        }

        // ── Hot-Plug / Disconnect ──
        public string? GetDevicePath() => _devicePath;

        public bool IsStillConnected()
        {
            try
            {
                if (_devicePath is null) return false;
                return DeviceList.Local.GetHidDevices(Vid, Pid)
                                     .Any(d => d.DevicePath == _devicePath);
            }
            catch
            {
                return false;
            }
        }

        public void CheckConnection()
        {
            lock (_lock)
            {
                if (_stream is null)
                {
                    // Vielleicht wurde das Pad gerade eingesteckt.
                    if (DeviceList.Local.GetHidDevices(Vid, Pid).Any(d => d.GetMaxFeatureReportLength() == ReportLen))
                    {
                        TryOpenDevice();
                        SetReady();
                        return;
                    }
                    return;
                }

                if (!IsStillConnected())
                {
                    Logger.WriteLine("[RazerCoolingPad] device unplugged – sending Off packet");
                    try { WriteOffPacket(); } catch { }
                    _stream?.Dispose();
                    _stream     = null;
                    _device     = null;
                    _devicePath = null;
                    IsDeviceReady = false;
                    Rpm = 0;
                    Disconnect?.Invoke(this, EventArgs.Empty);
                }
            }
        }
    }
}
