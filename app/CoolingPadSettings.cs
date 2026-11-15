using GHelper.Peripherals.CoolingPad;
using GHelper.UI;

namespace GHelper
{
    /// <summary>
    /// Steuerungs-Form für das Razer Laptop Cooling Pad.
    /// Bietet einen Slider (0–100 %), ein numerisches RPM-Feld (500–3200, Schritt 50)
    /// sowie Schnellwahl-Buttons (Min/Mid/Max) und Off.
    /// </summary>
    public class CoolingPadSettings : RForm
    {
        private readonly RazerCoolingPad _pad;

        private RTrackBar sliderRpm = null!;
        private RButton   buttonApply = null!;
        private RButton   buttonOff   = null!;
        private RButton   buttonMin   = null!;
        private RButton   buttonMid   = null!;
        private RButton   buttonMax   = null!;
        private Label     labelRpm    = null!;
        private Label     labelRpmValue = null!;
        private Label     labelStatus = null!;
        private Label     labelHint   = null!;
        private NumericUpDownWithUnit numericRpm = null!;

        private bool _suppressSliderEvents = false;
        private bool _suppressNumericEvents = false;

        public CoolingPadSettings(RazerCoolingPad pad)
        {
            _pad = pad;
            InitTheme();
            InitializeComponent();
            UpdateFromPad();
        }

        private void InitializeComponent()
        {
            Text = "Razer Cooling Pad";
            StartPosition = FormStartPosition.Manual;
            BackColor = formBack;
            ForeColor = foreMain;
            Font = new Font("Segoe UI", 9.75f);
            FormBorderStyle = FormBorderStyle.FixedSingle;
            MaximizeBox = false;
            MinimizeBox = false;
            ClientSize = new Size(380, 320);
            KeyPreview = true;

            var margin = 16;

            // ── Titel ──
            var title = new Label
            {
                Text = "Razer Cooling Pad",
                Font = new Font("Segoe UI", 12f, FontStyle.Bold),
                ForeColor = foreMain,
                BackColor = formBack,
                AutoSize = true,
                Location = new Point(margin, margin)
            };
            Controls.Add(title);

            int y = 50;

            // ── RPM-Label + aktueller Wert ──
            labelRpm = new Label
            {
                Text = "Fan speed",
                ForeColor = foreMain,
                BackColor = formBack,
                AutoSize = true,
                Location = new Point(margin, y)
            };
            labelRpmValue = new Label
            {
                Text = "–",
                Font = new Font("Segoe UI", 14f, FontStyle.Bold),
                ForeColor = colorStandard,
                BackColor = formBack,
                AutoSize = true,
                Location = new Point(ClientSize.Width - margin - 110, y - 4)
            };
            Controls.Add(labelRpm);
            Controls.Add(labelRpmValue);

            y += 32;

            // ── Slider (0–100) ──
            sliderRpm = new RTrackBar
            {
                Minimum = 0,
                Maximum = 100,
                Value = 0,
                TickFrequency = 10,
                Location = new Point(margin, y),
                Size = new Size(ClientSize.Width - 2 * margin, 45),
                BackColor = formBack,
                ForeColor = foreMain,
                AutoSize = false,
                SmallChange = 1,
                LargeChange = 10,
                Orientation = Orientation.Horizontal
            };
            sliderRpm.ValueChanged += SliderRpm_ValueChanged;
            Controls.Add(sliderRpm);

            y += 56;

            // ── RPM-Numerikfeld (500–3200, Schritt 50) ──
            var numericLabel = new Label
            {
                Text = "RPM:",
                ForeColor = foreMain,
                BackColor = formBack,
                AutoSize = true,
                Location = new Point(margin, y)
            };
            numericRpm = new NumericUpDownWithUnit
            {
                Minimum = RazerCoolingPad.MinRpm,
                Maximum = RazerCoolingPad.MaxRpm,
                Value = RazerCoolingPad.MinRpm,
                Increment = 50,
                Location = new Point(margin + 50, y - 2),
                Size = new Size(130, 28),
                Unit = "RPM",
                BackColor = buttonSecond,
                ForeColor = foreMain,
                BorderStyle = BorderStyle.None
            };
            numericRpm.ValueChanged += NumericRpm_ValueChanged;
            Controls.Add(numericLabel);
            Controls.Add(numericRpm);

            // Apply / Off-Buttons in derselben Zeile
            buttonApply = MakeButton("Apply", 100, buttonMain,   new Point(margin + 200, y - 4));
            buttonApply.Click += ButtonApply_Click;

            buttonOff = MakeButton("Off", 80, buttonSecond, new Point(margin + 306, y - 4));
            buttonOff.Click += ButtonOff_Click;

            Controls.Add(buttonApply);
            Controls.Add(buttonOff);

            y += 52;

            // ── Schnellwahl: Min / Mid / Max ──
            buttonMin = MakeQuickButton("Min (500)",   () => SetRpm(500),   new Point(margin, y));
            buttonMid = MakeQuickButton("Mid (1850)",  () => SetRpm(1850),  new Point(margin + 112, y));
            buttonMax = MakeQuickButton("Max (3200)",  () => SetRpm(3200),  new Point(margin + 224, y));
            Controls.Add(buttonMin);
            Controls.Add(buttonMid);
            Controls.Add(buttonMax);

            y += 52;

            // ── Status ──
            labelStatus = new Label
            {
                Text = "Ready",
                ForeColor = colorEco,
                BackColor = formBack,
                AutoSize = true,
                Location = new Point(margin, y)
            };
            Controls.Add(labelStatus);

            y += 24;

            // ── Hinweis ──
            labelHint = new Label
            {
                Text = "Tip: Keep Razer Synapse closed, or set the pad to Manual mode there.\nOtherwise both will fight for control.",
                ForeColor = colorGray,
                BackColor = formBack,
                AutoSize = false,
                MaximumSize = new Size(ClientSize.Width - 2 * margin, 0),
                Location = new Point(margin, y)
            };
            Controls.Add(labelHint);

            // ── Tastatur-Bindungen ──
            KeyDown += (s, e) =>
            {
                if (e.KeyCode == Keys.Escape) Close();
                if (e.KeyCode == Keys.Enter)  { SetRpm(RpmFromPercent(sliderRpm.Value)); e.Handled = true; }
                if (e.KeyCode == Keys.Up || e.KeyCode == Keys.Down)
                {
                    int delta = e.KeyCode == Keys.Up ? 1 : -1;
                    int next = Math.Clamp(sliderRpm.Value + delta, 0, 100);
                    sliderRpm.Value = next; // löst ValueChanged → SetRpm
                    e.Handled = true;
                }
            };
        }

        private RButton MakeButton(string text, int width, Color back, Point location)
        {
            var b = new RButton
            {
                Text = text,
                Size = new Size(width, 36),
                Location = location,
                BackColor = back,
                ForeColor = foreMain,
                FlatStyle = FlatStyle.Flat,
                Cursor = Cursors.Hand
            };
            b.FlatAppearance.BorderSize = 0;
            return b;
        }

        private RButton MakeQuickButton(string text, Action onClick, Point location)
        {
            var b = MakeButton(text, 100, buttonSecond, location);
            b.Click += (s, e) => onClick();
            return b;
        }

        // ── Interaktion ──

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
            SetRpm(RpmFromPercent(sliderRpm.Value));
        }

        private void ButtonOff_Click(object? sender, EventArgs e)
        {
            _pad.SetOff();
            _suppressSliderEvents = true; _suppressNumericEvents = true;
            try
            {
                sliderRpm.Value = 0;
                numericRpm.Value = RazerCoolingPad.MinRpm;
            }
            finally { _suppressSliderEvents = false; _suppressNumericEvents = false; }

            UpdateFromPad();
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
                UpdateFromPad();
                labelStatus.Text = "Applied";
                labelStatus.ForeColor = colorEco;
            }
            else
            {
                labelStatus.Text = "Failed – is Razer Synapse running?";
                labelStatus.ForeColor = colorTurbo;
            }
        }

        private void UpdateFromPad()
        {
            int rpm = _pad.Rpm;
            if (rpm <= 0) rpm = _pad.GetRpm();

            _suppressSliderEvents = true; _suppressNumericEvents = true;
            try
            {
                sliderRpm.Value = PercentFromRpm(rpm);
                numericRpm.Value = rpm > 0 ? rpm : RazerCoolingPad.MinRpm;
            }
            finally { _suppressSliderEvents = false; _suppressNumericEvents = false; }

            labelRpmValue.Text = rpm > 0 ? rpm + " RPM" : "Off";
            labelRpmValue.ForeColor = rpm > 0 ? colorStandard : colorGray;
        }
    }
}
