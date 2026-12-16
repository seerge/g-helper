using GHelper.Helpers;
using HidSharp;

namespace GHelper.Peripherals.CoolingPad
{
    /// <summary>
    /// Razer Laptop Cooling Pad (VID 0x1532, PID 0x0F43).
    /// Controls the fan directly via 91-byte HID Feature Reports, bypassing the
    /// pad's non-linear Smart Fan curve. RPM range: 500–3200 in steps of 50.
    /// </summary>
    public class RazerCoolingPad : IPeripheral, IDisposable
    {
        // HID protocol constants
        public const ushort Vid = 0x1532;
        public const ushort Pid = 0x0F43;
        public const int ReportLen = 91;
        private const byte ReportId = 0x00;
        public const int MinRpm = 500;
        public const int MaxRpm = 3200;

        // Payload offsets (1-based inside buf[0..90], where buf[0] is ReportId)
        private const int Off_ReportCode = 8;
        private const int Off_SubVer     = 9;
        private const int Off_CurveId    = 10;
        private const int Off_RpmL       = 11;
        private const int Off_RpmH       = 12;
        private const int Off_ChkL       = 89;
        private const int Off_ChkH       = 90;

        // Base 90-byte Razer protocol payload template; command and RPM bytes are populated per request.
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
        private HidDevice? _device;
        private string? _devicePath;

        public bool IsDeviceReady { get; private set; }
        public int Rpm { get; private set; }

        // Optional device path supplied by the detector; preferred on initial open.
        private readonly string? _preferredPath;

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
            // The pad has no physical RPM sensor; synchronize by opening the stream
            // (if needed) and reading back the last commanded RPM from the feature report.
            lock (_lock)
            {
                if (_stream is null)
                {
                    TryOpenDevice(_preferredPath);
                }
                if (_stream is not null)
                {
                    try
                    {
                        int readRpm = ReadRpm();
                        if (readRpm > 0) Rpm = readRpm;
                    }
                    catch { }
                }
                SetReady();
            }
        }

        public void ReadBattery()
        {
            // Not supported by this device.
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
            Dispose(sendOff: true);
        }

        internal void Dispose(bool sendOff)
        {
            lock (_lock)
            {
                if (sendOff)
                {
                    try { WriteOffPacket(); } catch { }
                }
                _stream?.Dispose();
                _stream = null;
                _device = null;
                _devicePath = null;
                IsDeviceReady = false;
                Rpm = 0;
            }
        }

        // Open / Close
        private void TryOpenDevice(string? preferredPath = null)
        {
            // Caller must hold _lock.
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

                _device = dev;
                _stream = s;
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

        // RPM Control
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
            int rpm = raw * 50;
            return (rpm >= MinRpm && rpm <= MaxRpm) ? rpm : 0;
        }

        public bool SetRpm(int rpm)
        {
            bool changed = false;

            lock (_lock)
            {
                if (_stream is null)
                {
                    // Reopen stream if the pad was temporarily disconnected.
                    TryOpenDevice(_preferredPath ?? _devicePath);
                    SetReady();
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
                buf[Off_ChkL]       = (byte)(buf[Off_RpmL] ^ buf[Off_RpmH] ^ 0x0B);
                buf[Off_ChkH]       = 0x00;

                try
                {
                    _stream.SetFeature(buf);
                    int prev = Rpm;
                    Rpm = raw * 50;
                    changed = prev != Rpm;
                }
                catch (Exception ex)
                {
                    Logger.WriteLine("[RazerCoolingPad] SetFeature failed: " + ex.Message);
                    return false;
                }
            }

            if (changed) RpmChanged?.Invoke(this, EventArgs.Empty);
            return true;
        }

        public void SetOff()
        {
            bool changed = false;

            lock (_lock)
            {
                try
                {
                    WriteOffPacket();
                    changed = Rpm != 0;
                    Rpm = 0;
                }
                catch { /* best effort */ }
            }

            if (changed) RpmChanged?.Invoke(this, EventArgs.Empty);
        }

        // Caller must hold _lock.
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

        // Hot-Plug / Disconnect
        public string? GetDevicePath()
        {
            lock (_lock)
            {
                return _devicePath;
            }
        }

        public bool IsStillConnected()
        {
            string? path = GetDevicePath();
            if (path is null) return false;

            try
            {
                return DeviceList.Local.GetHidDevices(Vid, Pid)
                                     .Any(d => d.DevicePath == path);
            }
            catch
            {
                return false;
            }
        }

        public void CheckConnection()
        {
            bool disconnected = false;

            lock (_lock)
            {
                if (_stream is null)
                {
                    // Device may have just been plugged in.
                    if (DeviceList.Local.GetHidDevices(Vid, Pid).Any(d => d.GetMaxFeatureReportLength() == ReportLen))
                    {
                        TryOpenDevice();
                        SetReady();
                    }
                    return;
                }

                if (!IsStillConnected())
                {
                    Logger.WriteLine("[RazerCoolingPad] device unplugged – cleaning up");
                    try { WriteOffPacket(); } catch { }
                    _stream?.Dispose();
                    _stream = null;
                    _device = null;
                    _devicePath = null;
                    IsDeviceReady = false;
                    Rpm = 0;
                    disconnected = true;
                }
            }

            // Invoke outside _lock to avoid AB-BA deadlocks with UI thread calls.
            if (disconnected)
            {
                Disconnect?.Invoke(this, EventArgs.Empty);
            }
        }
    }
}
