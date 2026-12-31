using GHelper.Display;
using GHelper.Input;
using GHelper.Mode;
using Microsoft.Win32;

namespace GHelper.Helpers
{
    internal class ClamshellModeControl
    {
        private readonly System.Timers.Timer lidSettleTimer = new() { AutoReset = false };
        private readonly object laptopScreenLock = new();
        private static bool LaptopScreenDisabled
        {
            get => AppConfig.Is("clamshell_screen_off");
            set => AppConfig.Set("clamshell_screen_off", value ? 1 : 0);
        }

        public ClamshellModeControl()
        {
            //Save current setting if hibernate or shutdown to prevent reverting the user set option.
            CheckAndSaveLidAction();
            lidSettleTimer.Elapsed += OnLidSettled;
        }


        public bool IsClamshellEnabled()
        {
            return AppConfig.Is("toggle_clamshell_mode");
        }

        public bool IsChargerConnected()
        {
            return SystemInformation.PowerStatus.PowerLineStatus == PowerLineStatus.Online;
        }

        public bool IsClamshellReady()
        {
            return ScreenNative.IsExternalDisplayConnected(true) && (IsChargerConnected() || AppConfig.Is("clamshell_battery"));
        }

        public void ToggleLidAction()
        {
            if (!IsClamshellEnabled())
            {
                return;
            }

            if (IsClamshellReady())
            {
                EnableClamshellMode();
            }
            else
            {
                DisableClamshellMode();
            }
        }

        public void ScheduleLidToggle()
        {
            if (!IsClamshellEnabled() && !LaptopScreenDisabled) return;
            if (!InputDispatcher.lidClose) Task.Run(ToggleLaptopScreen);
            lidSettleTimer.Interval = Math.Max(AppConfig.Get("clamshell_delay"), 2000);
            lidSettleTimer.Stop();
            lidSettleTimer.Start();
        }

        private void OnLidSettled(object? sender, System.Timers.ElapsedEventArgs e)
        {
            ToggleLidAction();
            ToggleLaptopScreen();
        }

        //Windows can turn internal screen back on under a closed lid when external display reconnects
        private void ToggleLaptopScreen()
        {
            lock (laptopScreenLock)
            {
                if (InputDispatcher.lidClose)
                {
                    if (IsClamshellEnabled() && ScreenNative.DisableLaptopScreen()) LaptopScreenDisabled = true;
                }
                else if (LaptopScreenDisabled)
                {
                    LaptopScreenDisabled = !ScreenNative.RestoreDisplays();
                }
            }
        }

        public static void DisableClamshellMode()
        {
            if (PowerNative.GetLidAction(true) == GetDefaultLidAction()) return;
            PowerNative.SetLidAction(GetDefaultLidAction(), true);
            Logger.WriteLine("Disengaging Clamshell Mode");
        }

        public static void EnableClamshellMode()
        {
            if (PowerNative.GetLidAction(true) == 0) return;
            PowerNative.SetLidAction(0, true);
            Logger.WriteLine("Engaging Clamshell Mode");
        }

        public void UnregisterDisplayEvents()
        {
            SystemEvents.DisplaySettingsChanged -= SystemEvents_DisplaySettingsChanged;
        }

        public void RegisterDisplayEvents()
        {
            SystemEvents.DisplaySettingsChanged += SystemEvents_DisplaySettingsChanged;
        }

        private void SystemEvents_DisplaySettingsChanged(object? sender, EventArgs e)
        {
            Logger.WriteLine("Display configuration changed.");

            if (IsClamshellEnabled())
            {
                ScheduleLidToggle();
                if (InputDispatcher.lidClose) Task.Run(ToggleLaptopScreen);
            }

            if (AppConfig.Is("screen_force"))
                ScreenControl.AutoScreen();
            else 
                ScreenControl.InitScreen();

            if (AppConfig.IsForceMiniled())
                ScreenControl.InitMiniled();

        }

        private static int CheckAndSaveLidAction()
        {
            if (AppConfig.Get("clamshell_default_lid_action", -1) != -1)
            {
                //Seting was alredy set. Do not touch it
                return AppConfig.Get("clamshell_default_lid_action", -1);
            }

            try
            {
                int val = PowerNative.GetLidAction(true);
                //If it is 0 then it is likely already set by clamshell mdoe
                //If 0 was set by the user, then why do they even use clamshell mode?
                //We only care about hibernate or shutdown setting here
                if (val == 2 || val == 3)
                {
                    AppConfig.Set("clamshell_default_lid_action", val);
                    return val;
                }
            } catch (Exception ex)
            {
                Logger.WriteLine("Can't get Lid Action: " + ex.ToString());
            }

            return 1;
        }

        //Power users can change that setting.
        //0 = Do nothing
        //1 = Sleep (default)
        //2 = Hibernate
        //3 = Shutdown
        private static int GetDefaultLidAction()
        {
            int val = AppConfig.Get("clamshell_default_lid_action", 1);

            if (val < 0 || val > 3)
            {
                val = 1;
            }

            return val;
        }
    }
}
