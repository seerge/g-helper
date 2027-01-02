using NAudio.CoreAudioApi;
using NAudio.CoreAudioApi.Interfaces;

namespace GHelper.Helpers;

// Observe the ASUS-managed microphone without toggling the endpoint a second time.
internal sealed class MicNotifications : IMMNotificationClient, IDisposable
{
    private MMDeviceEnumerator? enumerator;
    private MMDevice? device;
    private bool muted;
    private bool enabled;

    public void Enable(bool value)
    {
        if (!value) { Dispose(); return; }
        if (enabled && device != null) return;
        try
        {
            if (enumerator == null)
            {
                enumerator = new MMDeviceEnumerator();
                enumerator.RegisterEndpointNotificationCallback(this);
            }
            enabled = true;
            Bind();
        }
        catch (Exception ex)
        {
            Logger.WriteLine("Microphone notifications: " + ex.Message);
            Dispose();
        }
    }

    private static void Post(Action callback)
    {
        try { Program.settingsForm?.BeginInvoke(callback); }
        catch (InvalidOperationException) { } // Form closing
    }

    private void Bind()
    {
        if (!enabled) return;
        ReleaseDevice();
        try
        {
            var endpoint = enumerator!.GetDefaultAudioEndpoint(DataFlow.Capture, Role.Communications);
            device = endpoint;
            var volume = endpoint.AudioEndpointVolume;
            muted = volume.Mute;
            volume.OnVolumeNotification += data =>
            {
                bool next = data.Muted;
                Post(() =>
                {
                    if (!enabled || device != endpoint || muted == next) return;
                    muted = next;
                    Program.toast.RunToast(next ? Properties.Strings.Muted : Properties.Strings.Unmuted,
                        next ? ToastIcon.MicrophoneMute : ToastIcon.Microphone);
                });
            };
        }
        catch (Exception ex)
        {
            ReleaseDevice();
            Logger.WriteLine("Microphone unavailable: " + ex.Message);
        }
    }

    private void ReleaseDevice()
    {
        var old = device;
        device = null;
        try { old?.Dispose(); }
        catch (Exception ex) { Logger.WriteLine("Microphone cleanup: " + ex.Message); }
    }

    public void Dispose()
    {
        enabled = false;
        ReleaseDevice();
        if (enumerator == null) return;
        try { enumerator.UnregisterEndpointNotificationCallback(this); }
        catch (Exception ex) { Logger.WriteLine("Microphone callback: " + ex.Message); }
        enumerator.Dispose();
        enumerator = null;
    }

    public void OnDefaultDeviceChanged(DataFlow flow, Role role, string id)
    {
        if (flow == DataFlow.Capture && role == Role.Communications) Post(Bind);
    }

    public void OnDeviceStateChanged(string id, DeviceState state) { }
    public void OnDeviceAdded(string id) { }
    public void OnDeviceRemoved(string id) { }
    public void OnPropertyValueChanged(string id, PropertyKey key) { }
}
