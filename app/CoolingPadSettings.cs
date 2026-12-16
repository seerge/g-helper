using GHelper.Peripherals.CoolingPad;
using GHelper.UI;
using System.Runtime.InteropServices;

namespace GHelper
{
    /// <summary>
    /// Settings window for the Razer Laptop Cooling Pad.
    /// Provides a 0–100% slider, an RPM numeric input (500–3200, step 50),
    /// quick-select presets (Min/Mid/Max), and an Off button.
    /// </summary>
    public class CoolingPadSettings : RForm
    {
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool DestroyIcon(IntPtr hIcon);

        private readonly RazerCoolingPad _pad;
        private Icon? _windowIcon;

        private RTrackBar sliderRpm = null!;
        private RButton buttonApply = null!;
        private RButton buttonOff = null!;
        private RButton buttonMin = null!;
        private RButton buttonMid = null!;
        private RButton buttonMax = null!;
        private Label labelRpm = null!;
        private Label labelRpmValue = null!;
        private Label labelStatus = null!;
        private Label labelHint = null!;
        private NumericUpDownWithUnit numericRpm = null!;

        private bool _suppressSliderEvents = false;
        private bool _suppressNumericEvents = false;

        public CoolingPadSettings(RazerCoolingPad pad)
        {
            _pad = pad;
            InitializeComponent();
            InitTheme(true);
            ApplyWindowIcon();

            Shown += CoolingPadSettings_Shown;
            FormClosing += CoolingPadSettings_FormClosing;

            UpdateFromPad(readFromDevice: true);
        }

        private void InitializeComponent()
        {
            SuspendLayout();

            AutoScaleDimensions = new SizeF(96F, 96F);
            AutoScaleMode = AutoScaleMode.Dpi;
            Text = _pad.GetDisplayName();
            StartPosition = FormStartPosition.Manual;
            Font = new Font("Segoe UI", 9.75f);
            FormBorderStyle = FormBorderStyle.FixedSingle;
            MaximizeBox = false;
            MinimizeBox = false;
            ShowIcon = true;
            ShowInTaskbar = false;
            ClientSize = new Size(400, 320);
            KeyPreview = true;

            const int margin = 16;
            int contentWidth = ClientSize.Width - 2 * margin; // 368

            // Title
            var title = new Label
            {
                Text = _pad.GetDisplayName(),
                Font = new Font("Segoe UI", 12f, FontStyle.Bold),
                AutoSize = true,
                Location = new Point(margin, margin)
            };
            Controls.Add(title);

            int y = 50;

            // Fan speed label + live RPM value
            labelRpm = new Label
            {
                Text = Properties.Strings.FanSpeed,
                AutoSize = true,
                Location = new Point(margin, y + 4)
            };
            labelRpmValue = new Label
            {
                Text = "–",
                Font = new Font("Segoe UI", 14f, FontStyle.Bold),
                ForeColor = colorStandard,
                AutoSize = false,
                TextAlign = ContentAlignment.MiddleRight,
                Location = new Point(ClientSize.Width - margin - 184, y - 4),
                Size = new Size(184, 30)
            };
            Controls.Add(labelRpm);
            Controls.Add(labelRpmValue);

            y += 34;

            // Slider (0–100%)
            sliderRpm = new RTrackBar
            {
                Minimum = 0,
                Maximum = 100,
                Value = 0,
                TickFrequency = 10,
                Location = new Point(margin, y),
                Size = new Size(contentWidth, 45),
                AutoSize = false,
                SmallChange = 1,
                LargeChange = 10,
                Orientation = Orientation.Horizontal,
                AccessibleName = Properties.Strings.FanSpeed
            };
            sliderRpm.ValueChanged += SliderRpm_ValueChanged;
            Controls.Add(sliderRpm);

            y += 56;

            // Numeric RPM input (500–3200, step 50) + Apply / Off buttons
            var numericLabel = new Label
            {
                Text = "RPM:",
                AutoSize = true,
                Location = new Point(margin, y + 7)
            };
            numericRpm = new NumericUpDownWithUnit
            {
                Minimum = RazerCoolingPad.MinRpm,
                Maximum = RazerCoolingPad.MaxRpm,
                Value = RazerCoolingPad.MinRpm,
                Increment = 50,
                Location = new Point(margin + 48, y + 4),
                Size = new Size(124, 28),
                Unit = "RPM",
                BorderStyle = BorderStyle.None
            };
            numericRpm.ValueChanged += NumericRpm_ValueChanged;
            Controls.Add(numericLabel);
            Controls.Add(numericRpm);

            buttonApply = MakeButton(Properties.Strings.Apply, 92, secondary: false, new Point(margin + 184, y));
            buttonApply.Click += ButtonApply_Click;

            buttonOff = MakeButton(Properties.Strings.Off, 84, secondary: true, new Point(margin + 284, y));
            buttonOff.Click += ButtonOff_Click;

            Controls.Add(buttonApply);
            Controls.Add(buttonOff);

            y += 48;

            // Quick presets: Min / Mid / Max (flush across contentWidth with 8px gaps)
            buttonMin = MakeQuickButton("Min (500)",  117, () => SetRpm(500),  new Point(margin, y));
            buttonMid = MakeQuickButton("Mid (1850)", 118, () => SetRpm(1850), new Point(margin + 125, y));
            buttonMax = MakeQuickButton("Max (3200)", 117, () => SetRpm(3200), new Point(margin + 251, y));
            Controls.Add(buttonMin);
            Controls.Add(buttonMid);
            Controls.Add(buttonMax);

            y += 48;

            // Status
            labelStatus = new Label
            {
                Text = "Ready",
                ForeColor = colorEco,
                AutoSize = true,
                Location = new Point(margin, y)
            };
            Controls.Add(labelStatus);

            y += 26;

            // Hint
            labelHint = new Label
            {
                Text = "Tip: Keep Razer Synapse closed, or set the pad to Manual mode there.\nOtherwise both will fight for control.",
                ForeColor = colorGray,
                AutoSize = true,
                MaximumSize = new Size(contentWidth, 0),
                Location = new Point(margin, y)
            };
            Controls.Add(labelHint);

            // Keyboard shortcuts
            KeyDown += (s, e) =>
            {
                if (e.KeyCode == Keys.Escape)
                {
                    Close();
                    return;
                }
                if (e.KeyCode == Keys.Enter)
                {
                    SetRpm((int)numericRpm.Value);
                    e.Handled = true;
                    e.SuppressKeyPress = true;
                    return;
                }
                if ((e.KeyCode == Keys.Up || e.KeyCode == Keys.Down) && !numericRpm.ContainsFocus && !sliderRpm.Focused)
                {
                    int delta = e.KeyCode == Keys.Up ? 1 : -1;
                    sliderRpm.Value = Math.Clamp(sliderRpm.Value + delta, 0, 100);
                    e.Handled = true;
                    e.SuppressKeyPress = true;
                }
            };

            ResumeLayout(false);
            PerformLayout();
        }

        private void ApplyWindowIcon()
        {
            try
            {
                using var tinted = (Bitmap)ControlHelper.TintImage(Properties.Resources.icons8_fan_48, foreMain);
                IntPtr hIcon = tinted.GetHicon();
                try
                {
                    using var temp = Icon.FromHandle(hIcon);
                    _windowIcon = (Icon)temp.Clone();
                    Icon = _windowIcon;
                }
                finally
                {
                    DestroyIcon(hIcon);
                }
            }
            catch { }
        }

        private void CoolingPadSettings_Shown(object? sender, EventArgs e)
        {
            // Keep hint wrapped to the DPI-scaled client width and ensure vertical fit.
            int margin = labelHint.Left;
            labelHint.MaximumSize = new Size(ClientSize.Width - 2 * margin, 0);
            int minHeight = labelHint.Bottom + margin;
            if (ClientSize.Height < minHeight)
            {
                ClientSize = new Size(ClientSize.Width, minHeight);
            }

            // Position next to the main G-Helper settings window, staying within screen bounds.
            if (Program.settingsForm is not null && !Program.settingsForm.IsDisposed)
            {
                var screen = Screen.FromControl(Program.settingsForm).WorkingArea;
                int left = Program.settingsForm.Left - Width - 5;
                if (left < screen.Left)
                {
                    left = Program.settingsForm.Right + 5;
                }
                if (left + Width > screen.Right)
                {
                    left = screen.Right - Width;
                }

                int top = Program.settingsForm.Top;
                if (top + Height > screen.Bottom)
                {
                    top = Math.Max(screen.Top, screen.Bottom - Height);
                }

                Left = left;
                Top = top;
            }

            _pad.Disconnect += Pad_Disconnect;
        }

        private void CoolingPadSettings_FormClosing(object? sender, FormClosingEventArgs e)
        {
            _pad.Disconnect -= Pad_Disconnect;
        }

        private void Pad_Disconnect(object? sender, EventArgs e)
        {
            if (Disposing || IsDisposed) return;
            try { BeginInvoke(Close); } catch { }
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                _windowIcon?.Dispose();
                _windowIcon = null;
            }
            base.Dispose(disposing);
        }

        private static RButton MakeButton(string text, int width, bool secondary, Point location)
        {
            var b = new RButton
            {
                Text = text,
                Secondary = secondary,
                Size = new Size(width, 34),
                Location = location,
                FlatStyle = FlatStyle.Flat,
                Cursor = Cursors.Hand
            };
            b.FlatAppearance.BorderSize = 0;
            return b;
        }

        private static RButton MakeQuickButton(string text, int width, Action onClick, Point location)
        {
            var b = MakeButton(text, width, secondary: true, location);
            b.Click += (s, e) => onClick();
            return b;
        }

        // Interaction

        private void SliderRpm_ValueChanged(object? sender, EventArgs e)
        {
            if (_suppressSliderEvents) return;
            int rpm = RpmFromPercent(sliderRpm.Value);

            _suppressNumericEvents = true;
            try { if ((int)numericRpm.Value != rpm) numericRpm.Value = rpm; }
            finally { _suppressNumericEvents = false; }

            SetRpm(rpm);
        }

        private void NumericRpm_ValueChanged(object? sender, EventArgs e)
        {
            if (_suppressNumericEvents) return;
            int rpm = (int)numericRpm.Value;
            int pct = PercentFromRpm(rpm);

            _suppressSliderEvents = true;
            try { if (sliderRpm.Value != pct) sliderRpm.Value = pct; }
            finally { _suppressSliderEvents = false; }

            SetRpm(rpm);
        }

        private void ButtonApply_Click(object? sender, EventArgs e)
        {
            SetRpm((int)numericRpm.Value);
        }

        private void ButtonOff_Click(object? sender, EventArgs e)
        {
            _pad.SetOff();
            UpdateFromPad(readFromDevice: false);
            labelStatus.Text = "Fan stopped";
            labelStatus.ForeColor = colorEco;
        }

        private static int RpmFromPercent(int percent)
        {
            percent = Math.Clamp(percent, 0, 100);
            int rpm = RazerCoolingPad.MinRpm + (int)Math.Round(percent / 100f * (RazerCoolingPad.MaxRpm - RazerCoolingPad.MinRpm));
            rpm = (int)Math.Round(rpm / 50.0) * 50;
            return Math.Clamp(rpm, RazerCoolingPad.MinRpm, RazerCoolingPad.MaxRpm);
        }

        private static int PercentFromRpm(int rpm)
        {
            if (rpm <= 0) return 0;
            int range = RazerCoolingPad.MaxRpm - RazerCoolingPad.MinRpm;
            return Math.Clamp((int)Math.Round((rpm - RazerCoolingPad.MinRpm) * 100.0 / range), 0, 100);
        }

        private void SetRpm(int rpm)
        {
            bool ok = _pad.SetRpm(rpm);
            if (ok)
            {
                UpdateFromPad(readFromDevice: false);
                labelStatus.Text = "Applied";
                labelStatus.ForeColor = colorEco;
            }
            else
            {
                labelStatus.Text = "Failed – is Razer Synapse running?";
                labelStatus.ForeColor = colorTurbo;
            }
        }

        private void UpdateFromPad(bool readFromDevice = false)
        {
            int rpm = _pad.Rpm;
            if (readFromDevice && rpm <= 0) rpm = _pad.GetRpm();

            bool validRpm = rpm >= RazerCoolingPad.MinRpm && rpm <= RazerCoolingPad.MaxRpm;

            _suppressSliderEvents = true;
            _suppressNumericEvents = true;
            try
            {
                sliderRpm.Value = validRpm ? PercentFromRpm(rpm) : 0;
                numericRpm.Value = validRpm ? rpm : RazerCoolingPad.MinRpm;
            }
            finally
            {
                _suppressSliderEvents = false;
                _suppressNumericEvents = false;
            }

            labelRpmValue.Text = validRpm ? rpm + " RPM" : Properties.Strings.Off;
            labelRpmValue.ForeColor = validRpm ? colorStandard : colorGray;
        }
    }
}
