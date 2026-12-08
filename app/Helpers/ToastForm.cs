using System.Diagnostics;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Globalization;
using System.Drawing.Text;
using GHelper.USB;

namespace GHelper.Helpers
{

    static class Drawing
    {

        public static GraphicsPath RoundedRect(Rectangle bounds, int radius)
        {
            int diameter = radius * 2;
            Size size = new Size(diameter, diameter);
            Rectangle arc = new Rectangle(bounds.Location, size);
            GraphicsPath path = new GraphicsPath();

            if (radius == 0)
            {
                path.AddRectangle(bounds);
                return path;
            }

            path.AddArc(arc, 180, 90);
            arc.X = bounds.Right - diameter;
            path.AddArc(arc, 270, 90);
            arc.Y = bounds.Bottom - diameter;
            path.AddArc(arc, 0, 90);
            arc.X = bounds.Left;
            path.AddArc(arc, 90, 90);
            path.CloseFigure();
            return path;
        }

        public static void FillRoundedRectangle(this Graphics graphics, Brush brush, Rectangle bounds, int cornerRadius)
        {
            using (GraphicsPath path = RoundedRect(bounds, cornerRadius))
            {
                graphics.FillPath(brush, path);
            }
        }
    }

    public enum ToastIcon
    {
        BrightnessUp,
        BrightnessDown,
        BacklightUp,
        BacklightDown,
        Touchpad,
        Microphone,
        MicrophoneMute,
        FnLock,
        Battery,
        Charger,
        Controller,
        // --- drawn by code (see DrawGlyph) ---
        BacklightOff,
        BacklightLow,
        BacklightMid,
        BacklightMax,
        ModeSilent,
        ModeBalanced,
        ModeTurbo,
        ModeCustom,
        EffectStatic,
        EffectBreathe,
        EffectStrobe,
        EffectColorCycle,
        EffectRainbow,
        EffectStar,
        EffectRain,
        EffectHighlight,
        EffectLaser,
        EffectRipple,
        EffectComet,
        EffectFlash,
        EffectAudio,
        EffectAmbient,
        EffectBattery,
        EffectHeatmap,
        EffectGeneric,
        EffectAudioPulse,
        EffectGpuMode,
        EffectCustom,
        WinLockOn,
        WinLockOff
    }

    public class ToastForm : OSDNativeForm
    {

        protected static string toastText = "Balanced";
        protected static ToastIcon? toastIcon = null;

        protected static System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();

        public ToastForm()
        {
            timer.Tick += timer_Tick;
            timer.Enabled = false;
            timer.Interval = 2000;
        }

        // ---- Design settings (Armoury Crate style: flat, dark, icon on top, label below) ----
        private const int CardRadius = 6;
        private const int IconSize = 64;
        private const float TintAmount = 0.12f;   // how much keyboard color is mixed into the dark background (0 = none)

        private static readonly Font _toastFont = CreateToastFont();
        private static readonly Color _textColor = Color.White;
        private static readonly Color _iconColor = Color.White;
        private static readonly Color _baseColor = Color.FromArgb(18, 18, 20);
        private static readonly StringFormat _toastFormat = new StringFormat(StringFormat.GenericTypographic)
        {
            LineAlignment = StringAlignment.Center,
            Alignment = StringAlignment.Center,
            FormatFlags = StringFormatFlags.NoWrap
        };

        // Industrial / TUF-like look: Bahnschrift (built into Windows 10/11), with fallbacks
        private static Font CreateToastFont()
        {
            string[] candidates = { "Bahnschrift SemiBold", "Bahnschrift", "Segoe UI Semibold" };
            foreach (string name in candidates)
            {
                if (FontFamily.Families.Any(f => f.Name.Equals(name, StringComparison.OrdinalIgnoreCase)))
                    return new Font(name, 22f, FontStyle.Regular, GraphicsUnit.Pixel);
            }
            return new Font("Segoe UI", 22f, FontStyle.Regular, GraphicsUnit.Pixel);
        }

        private static bool TryGetPercent(string text, out int percent)
        {
            percent = 0;
            string t = text.Trim();
            if (!t.EndsWith("%")) return false;
            if (!int.TryParse(t.TrimEnd('%'), out percent)) return false;
            percent = Math.Clamp(percent, 0, 100);
            return true;
        }

        // Accent = keyboard color (falls back to an orange if the keyboard is black / off)
        private static Color GetAccent()
        {
            Color c = Aura.Color1;
            if (c.GetBrightness() < 0.15f && c.GetSaturation() < 0.2f) return Color.FromArgb(245, 166, 35);
            if (c.GetBrightness() < 0.4f)   // too dark: lighten it
                c = Color.FromArgb(c.R + (255 - c.R) * 4 / 10, c.G + (255 - c.G) * 4 / 10, c.B + (255 - c.B) * 4 / 10);
            return c;
        }

        // Very dark background with just a hint of the keyboard color
        private static Color GetBackground(Color accent)
        {
            int r = (int)(_baseColor.R + (accent.R - _baseColor.R) * TintAmount);
            int g = (int)(_baseColor.G + (accent.G - _baseColor.G) * TintAmount);
            int b = (int)(_baseColor.B + (accent.B - _baseColor.B) * TintAmount);
            return Color.FromArgb(r, g, b);
        }

        // ---- Icon selection helpers (called from InputDispatcher / Settings / ModeControl) ----
        public static ToastIcon IconForBacklight(int level) => level switch
        {
            <= 0 => ToastIcon.BacklightOff,
            1 => ToastIcon.BacklightLow,
            2 => ToastIcon.BacklightMid,
            _ => ToastIcon.BacklightMax
        };

        public static ToastIcon IconForMode(int mode) => mode switch
        {
            0 => ToastIcon.ModeBalanced,
            1 => ToastIcon.ModeTurbo,
            2 => ToastIcon.ModeSilent,
            _ => ToastIcon.ModeCustom
        };

        public static ToastIcon IconForAuraMode(int mode) => (AuraMode)mode switch
        {
            AuraMode.AuraStatic => ToastIcon.EffectStatic,
            AuraMode.AuraBreathe => ToastIcon.EffectBreathe,
            AuraMode.AuraStrobe => ToastIcon.EffectStrobe,
            AuraMode.AuraColorCycle => ToastIcon.EffectColorCycle,
            AuraMode.AuraRainbow => ToastIcon.EffectRainbow,
            AuraMode.GRADIENT => ToastIcon.EffectRainbow,
            AuraMode.Star => ToastIcon.EffectStar,
            AuraMode.Rain => ToastIcon.EffectRain,
            AuraMode.Highlight => ToastIcon.EffectHighlight,
            AuraMode.Laser => ToastIcon.EffectLaser,
            AuraMode.Ripple => ToastIcon.EffectRipple,
            AuraMode.Comet => ToastIcon.EffectComet,
            AuraMode.Flash => ToastIcon.EffectFlash,
            AuraMode.AUDIO => ToastIcon.EffectAudio,
            AuraMode.AUDIOPULSE => ToastIcon.EffectAudioPulse,
            AuraMode.AMBIENT => ToastIcon.EffectAmbient,
            AuraMode.BATTERY => ToastIcon.EffectBattery,
            AuraMode.HEATMAP => ToastIcon.EffectHeatmap,
            AuraMode.GPUMODE => ToastIcon.EffectGpuMode,
            AuraMode.CUSTOM => ToastIcon.EffectCustom,
            _ => ToastIcon.EffectGeneric
        };

        // One single stroke width for every code-drawn icon (in the 64x64 design space)
        private const float Stroke = 4.5f;

        private static Pen RoundPen(Color color, float width = Stroke) => new Pen(color, width)
        {
            StartCap = LineCap.Round,
            EndCap = LineCap.Round,
            LineJoin = LineJoin.Round
        };

        private static void DrawDot(Graphics g, Brush brush, float x, float y)
            => g.FillEllipse(brush, x - Stroke / 2, y - Stroke / 2, Stroke, Stroke);

        private static void DrawKeyboardBody(Graphics g, Pen pen, Brush brush, Rectangle body, int rows)
        {
            using (GraphicsPath path = Drawing.RoundedRect(body, 4))
                g.DrawPath(pen, path);

            for (int row = 0; row < rows; row++)
                for (int i = 0; i < 4; i++)
                    DrawDot(g, brush, body.X + 12 + i * 11, body.Y + 8 + row * 8);

            g.DrawLine(pen, body.X + 16, body.Bottom - 8, body.Right - 16, body.Bottom - 8);
        }

        // ---- Mode icons: original G-Helper icons traced to vector paths (M/L/C/Z in a 64x64 space) ----
        private static readonly Dictionary<ToastIcon, GraphicsPath> _modePaths = new();

        private static GraphicsPath GetModePath(ToastIcon icon)
        {
            if (_modePaths.TryGetValue(icon, out GraphicsPath? cached)) return cached;

            string data = ModeCustomPath;

            GraphicsPath path = BuildPath(data);
            _modePaths[icon] = path;
            return path;
        }

        private static GraphicsPath BuildPath(string data)
        {
            var path = new GraphicsPath(FillMode.Alternate);
            string[] t = data.Split(' ', StringSplitOptions.RemoveEmptyEntries);
            int i = 0;
            PointF cur = default;

            PointF Read()
            {
                float x = float.Parse(t[i++], CultureInfo.InvariantCulture);
                float y = float.Parse(t[i++], CultureInfo.InvariantCulture);
                return new PointF(x, y);
            }

            while (i < t.Length)
            {
                switch (t[i++])
                {
                    case "M":
                        path.StartFigure();
                        cur = Read();
                        break;
                    case "L":
                        {
                            PointF p = Read();
                            path.AddLine(cur, p);
                            cur = p;
                            break;
                        }
                    case "C":
                        {
                            PointF c1 = Read();
                            PointF c2 = Read();
                            PointF e = Read();
                            path.AddBezier(cur, c1, c2, e);
                            cur = e;
                            break;
                        }
                    case "Z":
                        path.CloseFigure();
                        break;
                }
            }
            return path;
        }

        private const string ModeCustomPath = "M 27.56 58.11 C 24.74 57.89 23.39 57.57 22.30 56.88 C 21.98 56.68 21.34 56.39 20.89 56.24 C 19.80 55.88 19.30 55.62 18.54 55.02 C 18.19 54.74 17.57 54.35 17.15 54.14 C 15.34 53.22 10.74 48.72 9.80 46.95 C 9.54 46.47 9.14 45.81 8.89 45.48 C 8.45 44.90 8.28 44.55 7.75 43.10 C 7.61 42.72 7.32 42.18 7.11 41.92 C 6.27 40.87 6.04 40.04 5.67 36.69 C 5.41 34.33 5.38 29.77 5.61 27.69 C 6.04 23.74 6.22 23.03 7.16 21.74 C 7.39 21.43 7.75 20.67 7.97 20.05 C 8.21 19.39 8.59 18.66 8.90 18.25 C 9.18 17.87 9.64 17.14 9.92 16.62 C 10.65 15.24 15.36 10.55 16.75 9.82 C 17.27 9.55 17.95 9.12 18.27 8.87 C 18.60 8.61 19.34 8.23 19.94 8.01 C 21.24 7.54 21.38 7.47 22.19 6.86 C 23.91 5.56 31.04 5.04 37.22 5.75 C 40.36 6.11 40.73 6.22 42.21 7.30 C 42.43 7.46 43.06 7.75 43.60 7.94 C 44.14 8.12 44.89 8.49 45.26 8.76 C 45.63 9.03 46.36 9.47 46.88 9.75 C 48.72 10.74 53.21 15.32 54.14 17.15 C 54.35 17.57 54.74 18.19 55.02 18.54 C 55.58 19.25 55.90 19.83 56.12 20.56 C 56.20 20.84 56.57 21.68 56.95 22.44 C 58.00 24.57 58.34 27.50 58.21 33.18 C 58.10 37.97 57.79 39.97 56.94 41.38 C 56.69 41.78 56.36 42.50 56.19 42.98 C 55.82 44.08 55.71 44.29 55.06 45.12 C 54.77 45.50 54.33 46.21 54.09 46.70 C 53.62 47.63 52.58 48.95 51.63 49.81 C 51.33 50.09 50.85 50.56 50.57 50.86 C 49.06 52.49 47.82 53.52 46.70 54.09 C 46.21 54.33 45.50 54.77 45.12 55.07 C 44.36 55.66 43.93 55.89 43.19 56.12 C 42.91 56.20 42.07 56.58 41.31 56.95 C 39.77 57.71 38.92 57.90 36.01 58.12 C 34.10 58.27 29.43 58.26 27.56 58.11 Z M 33.50 53.25 C 34.09 53.17 35.38 52.90 36.38 52.63 C 37.37 52.36 38.60 52.04 39.10 51.93 C 39.79 51.78 40.21 51.59 40.79 51.17 C 41.22 50.87 42.07 50.38 42.69 50.08 C 45.05 48.94 48.96 45.07 49.97 42.88 C 50.20 42.36 50.64 41.60 50.94 41.17 C 51.60 40.25 51.77 39.83 52.18 38.12 C 52.36 37.40 52.64 36.31 52.81 35.70 C 53.43 33.46 53.50 31.05 53.00 28.90 C 52.49 26.69 51.71 23.79 51.54 23.44 C 51.43 23.23 51.13 22.78 50.87 22.44 C 50.61 22.09 50.17 21.33 49.89 20.74 C 48.98 18.81 45.16 14.86 43.43 14.05 C 42.89 13.79 42.07 13.35 41.62 13.07 C 40.58 12.40 40.30 12.29 39.04 12.00 C 38.47 11.86 37.62 11.58 37.17 11.38 C 34.05 9.96 29.46 9.94 26.71 11.33 C 26.38 11.50 25.46 11.80 24.66 12.01 C 23.04 12.43 23.08 12.42 21.78 13.26 C 21.26 13.60 20.79 13.87 20.73 13.87 C 20.66 13.88 20.27 14.04 19.85 14.25 C 19.25 14.55 18.63 15.10 16.84 16.89 C 14.74 19.01 14.56 19.23 14.09 20.22 C 13.82 20.81 13.33 21.70 13.00 22.20 C 12.58 22.85 12.33 23.41 12.14 24.15 C 11.84 25.35 11.54 26.24 11.07 27.35 C 10.54 28.61 10.36 29.73 10.35 31.81 C 10.35 34.12 10.49 34.93 11.19 36.69 C 11.50 37.44 11.86 38.52 12.00 39.07 C 12.31 40.35 12.53 40.87 13.11 41.74 C 13.36 42.12 13.81 42.92 14.09 43.50 C 14.56 44.45 14.80 44.75 16.46 46.40 C 18.90 48.82 19.48 49.29 20.75 49.89 C 21.33 50.17 22.11 50.62 22.47 50.89 C 23.30 51.52 23.96 51.80 25.18 52.05 C 25.71 52.16 26.72 52.41 27.42 52.62 C 29.88 53.33 31.48 53.49 33.50 53.25 Z M 22.28 45.74 C 21.34 45.37 20.39 44.43 19.31 42.82 C 17.86 40.64 17.78 39.33 19.00 37.75 C 19.18 37.51 19.55 36.95 19.82 36.50 C 20.44 35.46 21.23 34.62 22.25 33.90 C 22.70 33.58 23.33 33.08 23.67 32.79 C 24.34 32.19 24.94 32.02 25.49 32.25 C 26.04 32.47 27.40 33.96 27.87 34.84 C 28.18 35.42 28.45 35.73 28.95 36.07 C 29.95 36.76 30.07 37.09 30.05 39.12 C 30.02 41.66 29.53 43.55 28.82 43.83 C 28.72 43.86 28.38 44.23 28.05 44.65 C 27.19 45.75 26.75 45.92 24.62 45.96 C 23.16 46.00 22.85 45.97 22.28 45.74 Z M 41.15 40.12 C 39.74 39.98 38.87 39.71 38.17 39.17 C 37.54 38.69 36.74 38.26 35.95 37.98 C 34.86 37.60 34.62 36.98 35.26 36.18 C 35.88 35.40 37.10 32.81 37.26 31.96 C 37.53 30.42 37.76 30.24 40.60 29.29 C 43.39 28.37 43.81 28.38 45.95 29.45 C 47.67 30.30 47.80 30.45 48.37 32.16 C 48.88 33.70 48.88 34.55 48.36 36.12 C 47.97 37.31 47.96 37.32 46.77 38.48 C 45.39 39.81 45.17 39.93 43.83 40.11 C 42.77 40.26 42.67 40.26 41.15 40.12 Z M 31.16 34.13 C 30.26 33.91 29.83 33.42 29.61 32.36 C 29.28 30.70 30.17 29.59 31.84 29.60 C 33.35 29.61 34.02 30.21 34.10 31.62 C 34.19 33.14 33.71 33.90 32.51 34.12 C 31.77 34.26 31.73 34.26 31.16 34.13 Z M 26.63 27.99 C 26.46 27.92 26.01 27.57 25.63 27.20 C 25.25 26.84 24.47 26.30 23.90 26.00 C 22.19 25.12 21.58 23.95 21.57 21.50 C 21.56 19.32 21.75 18.81 23.04 17.59 C 24.57 16.14 24.77 16.06 27.19 16.06 C 29.00 16.06 29.24 16.09 29.75 16.34 C 31.11 17.01 33.27 19.55 33.71 20.99 C 33.97 21.86 34.25 24.51 34.13 25.04 C 33.88 26.14 33.43 26.44 32.09 26.40 C 31.04 26.37 30.43 26.58 29.94 27.12 C 29.28 27.85 27.47 28.32 26.63 27.99 Z";

        // Draws the code-made icons in a 64x64 design space scaled to the target rectangle
        private static void DrawGlyph(Graphics g, ToastIcon icon, Rectangle r, Color color, Color accent, Color background)
        {
            GraphicsState state = g.Save();
            g.TranslateTransform(r.X, r.Y);
            g.ScaleTransform(r.Width / 64f, r.Height / 64f);
            g.SmoothingMode = SmoothingMode.AntiAlias;

            using Pen pen = RoundPen(color);
            using Pen dimPen = RoundPen(Color.FromArgb(70, color));
            using Pen accentPen = RoundPen(accent);
            using SolidBrush brush = new SolidBrush(color);

            switch (icon)
            {
                // ---------- Keyboard backlight: a sun rising behind the keyboard ----------
                case ToastIcon.BacklightOff:
                case ToastIcon.BacklightLow:
                case ToastIcon.BacklightMid:
                case ToastIcon.BacklightMax:
                    {
                        int level = (int)icon - (int)ToastIcon.BacklightOff;

                        if (level > 0)
                        {
                            const float sr = 10f;                                   // sun radius
                            float cy = level == 1 ? 40f : level == 2 ? 34f : 28f;  // sun height (keyboard top is at y = 36)

                            // only the part of the sun that is above the keyboard is drawn
                            float t = Math.Clamp((36f - cy) / sr, -1f, 1f);
                            float a = (float)(Math.Asin(t) * 180.0 / Math.PI);
                            g.DrawArc(accentPen, 32 - sr, cy - sr, sr * 2, sr * 2, 180 - a, 180 + 2 * a);

                            double[] rays = level == 2 ? new[] { -90.0, -45.0, -135.0 }
                                          : level == 3 ? new[] { -90.0, -45.0, -135.0, 0.0, 180.0 }
                                          : Array.Empty<double>();

                            foreach (double deg in rays)
                            {
                                double rad = deg * Math.PI / 180.0;
                                g.DrawLine(accentPen,
                                    (float)(32 + Math.Cos(rad) * 16), (float)(cy + Math.Sin(rad) * 16),
                                    (float)(32 + Math.Cos(rad) * 22), (float)(cy + Math.Sin(rad) * 22));
                            }
                        }

                        DrawKeyboardBody(g, pen, brush, new Rectangle(4, 36, 56, 24), 1);

                        if (level == 0)
                        {
                            // slash with a clear gap around it (drawn in the card color)
                            using Pen gap = RoundPen(background, Stroke + 9f);
                            g.DrawLine(gap, 10, 8, 54, 58);
                            g.DrawLine(pen, 10, 8, 54, 58);
                        }
                        break;
                    }

                // ---------- Performance modes ----------
                case ToastIcon.ModeCustom:   // original G-Helper fan icon, traced to a vector (no pixelation)
                    g.FillPath(brush, GetModePath(icon));
                    break;

                case ToastIcon.ModeSilent:   // gauge + leaf
                case ToastIcon.ModeBalanced: // gauge, needle at full speed ("Performance")
                case ToastIcon.ModeTurbo:    // gauge + rocket
                    {
                        // small, round dial: 150 degrees centered on top (pivot at 30, 43)
                        g.DrawArc(pen, 6, 19, 48, 48, 195, 150);

                        // every object points at full speed and breaks out of the dial
                        GraphicsState pointer = g.Save();
                        g.TranslateTransform(30, 43);
                        g.RotateTransform(-30);

                        if (icon == ToastIcon.ModeSilent)
                        {
                            // big leaf, with a gap in the dial where it crosses it
                            const float k = 1.5f;
                            g.TranslateTransform(15.75f, 0);
                            g.ScaleTransform(k, k);
                            g.TranslateTransform(-11.5f, 0);

                            using (var leaf = new GraphicsPath())
                            {
                                leaf.AddBezier(2f, 0f, 4f, -11f, 15f, -11f, 21f, 0f);
                                leaf.AddBezier(21f, 0f, 15f, 11f, 4f, 11f, 2f, 0f);
                                leaf.CloseFigure();

                                using (Pen halo = RoundPen(background, 5f / k))
                                    g.DrawPath(halo, leaf);
                                g.FillPath(brush, leaf);
                            }
                            using (Pen stem = RoundPen(color, Stroke / k))
                                g.DrawLine(stem, 2, 0, 0, 0);
                            using (Pen vein = RoundPen(background, 2.6f / k))
                            {
                                g.DrawLine(vein, 6, 0, 16, 0);
                                g.DrawLine(vein, 10, 0, 14, -4);
                                g.DrawLine(vein, 10, 0, 14, 4);
                            }
                        }
                        else if (icon == ToastIcon.ModeBalanced)
                        {
                            g.DrawLine(pen, 0, 0, 20, 0);
                            g.FillEllipse(brush, -5, -5, 10, 10);
                        }
                        else
                        {
                            // big rocket (nose toward the end of the dial), with a gap in the dial where it crosses it
                            const float k = 1.3f;
                            g.TranslateTransform(8.25f, 0);
                            g.ScaleTransform(k, k);
                            g.TranslateTransform(-5.5f, 0);

                            using (var rocket = new GraphicsPath(FillMode.Winding))
                            {
                                rocket.AddBezier(23f, 0f, 18f, -3f, 13f, -4.8f, 8f, -4.8f);
                                rocket.AddLine(8f, -4.8f, -1f, -4.8f);
                                rocket.AddLine(-1f, -4.8f, -1f, 4.8f);
                                rocket.AddLine(-1f, 4.8f, 8f, 4.8f);
                                rocket.AddBezier(8f, 4.8f, 13f, 4.8f, 18f, 3f, 23f, 0f);
                                rocket.CloseFigure();
                                rocket.AddPolygon(new PointF[] { new(5f, -4.5f), new(0f, -9.5f), new(-2.5f, -9.5f), new(-1f, -4.5f) });
                                rocket.AddPolygon(new PointF[] { new(5f, 4.5f), new(-1f, 4.5f), new(-2.5f, 9.5f), new(0f, 9.5f) });
                                rocket.AddPolygon(new PointF[] { new(-3f, -2.8f), new(-9f, 0f), new(-3f, 2.8f) });   // flame

                                using (Pen halo = RoundPen(background, 5f / k))
                                    g.DrawPath(halo, rocket);
                                g.FillPath(brush, rocket);
                            }
                            using (var window = new SolidBrush(background))
                                g.FillEllipse(window, 10.8f, -2.1f, 4.2f, 4.2f);
                        }

                        g.Restore(pointer);
                        break;
                    }

                // ---------- Custom (sliders) ----------
                case ToastIcon.EffectCustom:
                    {
                        int[] knobs = { 40, 22, 46 };
                        for (int i = 0; i < 3; i++)
                        {
                            int y = 16 + i * 16;
                            g.DrawLine(pen, 8, y, knobs[i] - 7, y);
                            g.DrawLine(pen, knobs[i] + 7, y, 56, y);
                            g.DrawEllipse(pen, knobs[i] - 5, y - 5, 10, 10);
                        }
                        break;
                    }

                // ---------- Keyboard effects ----------
                case ToastIcon.EffectStatic:
                    g.DrawEllipse(pen, 8, 8, 48, 48);
                    g.DrawEllipse(pen, 26, 26, 12, 12);
                    break;
                case ToastIcon.EffectBreathe:
                    g.DrawLines(pen, new Point[] { new(4, 34), new(18, 34), new(26, 12), new(37, 52), new(45, 34), new(60, 34) });
                    break;
                case ToastIcon.EffectStrobe:
                    g.DrawPolygon(pen, new Point[] { new(20, 18), new(34, 32), new(20, 46), new(6, 32) });
                    g.DrawPolygon(pen, new Point[] { new(47, 23), new(56, 32), new(47, 41), new(38, 32) });
                    break;
                case ToastIcon.EffectColorCycle:
                    g.DrawArc(pen, 8, 8, 48, 48, 100, 100);
                    g.DrawArc(pen, 8, 8, 48, 48, 280, 100);
                    g.DrawEllipse(pen, 27, 27, 10, 10);
                    break;
                case ToastIcon.EffectRainbow:
                    g.DrawArc(pen, 4, 22, 56, 56, 180, 180);
                    g.DrawArc(pen, 13, 31, 38, 38, 180, 180);
                    g.DrawArc(pen, 22, 40, 20, 20, 180, 180);
                    break;
                case ToastIcon.EffectStar:
                    g.DrawPolygon(pen, new Point[] { new(32, 5), new(39, 25), new(59, 32), new(39, 39), new(32, 59), new(25, 39), new(5, 32), new(25, 25) });
                    break;
                case ToastIcon.EffectRain:
                    g.DrawLine(pen, 18, 8, 10, 28);
                    g.DrawLine(pen, 36, 6, 28, 26);
                    g.DrawLine(pen, 54, 10, 46, 30);
                    g.DrawLine(pen, 26, 38, 18, 58);
                    g.DrawLine(pen, 46, 40, 38, 60);
                    break;
                case ToastIcon.EffectHighlight:
                    g.DrawEllipse(pen, 23, 23, 18, 18);
                    for (int k = 0; k < 8; k++)
                    {
                        double a = k * Math.PI / 4;
                        g.DrawLine(pen,
                            (float)(32 + Math.Cos(a) * 19), (float)(32 + Math.Sin(a) * 19),
                            (float)(32 + Math.Cos(a) * 28), (float)(32 + Math.Sin(a) * 28));
                    }
                    break;
                case ToastIcon.EffectLaser:
                    g.DrawLine(pen, 8, 56, 41, 23);
                    g.DrawEllipse(pen, 40, 6, 16, 16);
                    break;
                case ToastIcon.EffectRipple:
                    g.DrawEllipse(pen, 26, 26, 12, 12);
                    g.DrawEllipse(pen, 11, 11, 42, 42);
                    g.DrawEllipse(dimPen, 2, 2, 60, 60);
                    break;
                case ToastIcon.EffectComet:
                    g.DrawEllipse(pen, 34, 30, 20, 20);
                    g.DrawLine(pen, 31, 34, 8, 12);
                    g.DrawLine(dimPen, 25, 46, 8, 30);
                    g.DrawLine(dimPen, 38, 26, 22, 10);
                    break;
                case ToastIcon.EffectFlash:
                    g.DrawPolygon(pen, new Point[] { new(36, 4), new(14, 34), new(28, 34), new(24, 60), new(50, 26), new(36, 26) });
                    break;
                case ToastIcon.EffectAudio: // Audio Spectrum: equalizer bars on a baseline
                    {
                        int[] heights = { 18, 34, 50, 28, 42 };
                        for (int i = 0; i < 5; i++)
                            g.DrawLine(pen, 10 + i * 11, 56, 10 + i * 11, 56 - heights[i]);
                        break;
                    }
                case ToastIcon.EffectAudioPulse: // Audio Pulse: centered sound wave
                    {
                        int[] heights = { 10, 26, 44, 56, 44, 26, 10 };
                        for (int i = 0; i < 7; i++)
                            g.DrawLine(pen, 8 + i * 8, 32 - heights[i] / 2, 8 + i * 8, 32 + heights[i] / 2);
                        break;
                    }
                case ToastIcon.EffectAmbient: // screen with light spilling out
                    {
                        using (GraphicsPath screen = Drawing.RoundedRect(new Rectangle(8, 22, 48, 28), 4))
                            g.DrawPath(pen, screen);
                        g.DrawLine(pen, 32, 50, 32, 56);
                        g.DrawLine(pen, 22, 58, 42, 58);
                        g.DrawLine(pen, 18, 15, 14, 8);
                        g.DrawLine(pen, 32, 13, 32, 5);
                        g.DrawLine(pen, 46, 15, 50, 8);
                        break;
                    }
                case ToastIcon.EffectGpuMode: // graphics card
                    {
                        using (GraphicsPath card = Drawing.RoundedRect(new Rectangle(4, 14, 56, 32), 5))
                            g.DrawPath(pen, card);
                        g.DrawEllipse(pen, 32, 21, 18, 18);
                        g.DrawLine(pen, 12, 26, 22, 26);
                        g.DrawLine(pen, 12, 34, 22, 34);
                        for (int i = 0; i < 4; i++)
                            g.DrawLine(pen, 12 + i * 12, 55, 16 + i * 12, 55);
                        break;
                    }
                case ToastIcon.EffectBattery:
                    {
                        using (GraphicsPath body = Drawing.RoundedRect(new Rectangle(6, 18, 46, 28), 5))
                            g.DrawPath(pen, body);
                        g.DrawLine(pen, 58, 27, 58, 37);
                        using (GraphicsPath fill = Drawing.RoundedRect(new Rectangle(12, 24, 34, 16), 2))
                            g.FillPath(brush, fill);
                        break;
                    }
                case ToastIcon.EffectHeatmap: // thermometer (one continuous outline)
                    {
                        using (var thermo = new GraphicsPath())
                        {
                            thermo.AddArc(25, 5, 14, 14, 180, 180);          // top of the tube
                            thermo.AddArc(20, 35, 24, 24, 305.7f, 288.6f);   // bulb (joins the tube sides)
                            thermo.CloseFigure();
                            g.DrawPath(pen, thermo);
                        }
                        g.DrawLine(pen, 32, 24, 32, 46);                      // mercury
                        g.FillEllipse(brush, 26, 41, 12, 12);
                        g.DrawLine(pen, 46, 14, 54, 14);                      // scale
                        g.DrawLine(pen, 46, 24, 54, 24);
                        break;
                    }
                default: // EffectGeneric
                    DrawKeyboardBody(g, pen, brush, new Rectangle(4, 14, 56, 36), 2);
                    break;
            }

            g.Restore(state);
        }

        // Every overlay has the same size
        private const int ToastWidth = 280;
        private const int ToastHeight = 150;

        private static int MeasureWidth() => ToastWidth;

        private static int MeasureHeight() => ToastHeight;

        protected override void PerformPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;

            Color accent = GetAccent();
            Color bg = GetBackground(accent);
            bool isPercent = TryGetPercent(toastText, out int percent);

            // TUF-style box: cut corners (top-left / bottom-right), accent outline with a soft glow
            const float inset = 3f;
            const float cut = 18f;
            float right = Bound.Width - inset;
            float bottom = Bound.Height - inset;

            using (GraphicsPath cardPath = new GraphicsPath())
            {
                cardPath.AddPolygon(new PointF[]
                {
                    new(inset + cut, inset), new(right, inset), new(right, bottom - cut),
                    new(right - cut, bottom), new(inset, bottom), new(inset, inset + cut)
                });

                using (var bgBrush = new SolidBrush(Color.FromArgb(240, bg)))
                    g.FillPath(bgBrush, cardPath);

                using (var glow = new Pen(Color.FromArgb(45, accent), 6f) { LineJoin = LineJoin.Round })
                    g.DrawPath(glow, cardPath);

                using (var border = new Pen(accent, 2f) { LineJoin = LineJoin.Miter })
                    g.DrawPath(border, cardPath);
            }

            using Bitmap? icon = toastIcon switch
            {
                ToastIcon.BrightnessUp => Properties.Resources.brightness_up,
                ToastIcon.BrightnessDown => Properties.Resources.brightness_down,
                ToastIcon.BacklightUp => Properties.Resources.backlight_up,
                ToastIcon.BacklightDown => Properties.Resources.backlight_down,
                ToastIcon.Microphone => Properties.Resources.icons8_microphone_96,
                ToastIcon.MicrophoneMute => Properties.Resources.icons8_mute_unmute_96,
                ToastIcon.Touchpad => Properties.Resources.icons8_touchpad_96,
                ToastIcon.FnLock => Properties.Resources.icons8_function,
                ToastIcon.Battery => Properties.Resources.icons8_charged_battery_96,
                ToastIcon.Charger => Properties.Resources.icons8_charging_battery_96,
                ToastIcon.Controller => Properties.Resources.icons8_controller_96,
                _ => null
            };

            bool isGlyph = icon is null && toastIcon >= ToastIcon.BacklightOff;

            int textTop;
            int textHeight;

            if (isGlyph || icon is not null)
            {
                Rectangle dest = new Rectangle((Bound.Width - IconSize) / 2, 20, IconSize, IconSize);

                if (isGlyph)
                {
                    DrawGlyph(g, toastIcon!.Value, dest, _iconColor, accent, bg);
                }
                else
                {
                    // Bitmap icon tinted light grey (keeps transparency)
                    var matrix = new ColorMatrix(new float[][]
                    {
                        new float[] { 0, 0, 0, 0, 0 },
                        new float[] { 0, 0, 0, 0, 0 },
                        new float[] { 0, 0, 0, 0, 0 },
                        new float[] { 0, 0, 0, 1, 0 },
                        new float[] { _iconColor.R / 255f, _iconColor.G / 255f, _iconColor.B / 255f, 0, 1 }
                    });
                    using var attrs = new ImageAttributes();
                    attrs.SetColorMatrix(matrix);
                    g.DrawImage(icon!, dest, 0, 0, icon!.Width, icon.Height, GraphicsUnit.Pixel, attrs);
                }

                textTop = 20 + IconSize + 6;
                textHeight = 34;
            }
            else
            {
                textTop = 0;
                textHeight = Bound.Height - 4;
            }

            // Same box size for everything: long texts are shrunk to fit instead of widening the box
            Font textFont = _toastFont;
            float availableWidth = Bound.Width - 40;
            SizeF textSize = g.MeasureString(toastText, _toastFont, int.MaxValue, StringFormat.GenericTypographic);
            if (textSize.Width > availableWidth)
                textFont = new Font(_toastFont.FontFamily, Math.Max(13f, _toastFont.Size * availableWidth / textSize.Width), _toastFont.Style, GraphicsUnit.Pixel);

            using (var textBrush = new SolidBrush(_textColor))
                g.DrawString(toastText, textFont, textBrush, new Rectangle(8, textTop, Bound.Width - 16, textHeight), _toastFormat);

            if (!ReferenceEquals(textFont, _toastFont)) textFont.Dispose();

            // Progress bar for percentages (brightness...)
            if (isPercent)
            {
                int margin = 28;
                Rectangle track = new Rectangle(margin, Bound.Height - 18, Bound.Width - margin * 2, 5);
                using (var trackBrush = new SolidBrush(Color.FromArgb(60, 255, 255, 255)))
                    g.FillRoundedRectangle(trackBrush, track, 2);

                int fillWidth = Math.Max(5, track.Width * percent / 100);
                using (var fillBrush = new SolidBrush(accent))
                    g.FillRoundedRectangle(fillBrush, new Rectangle(track.X, track.Y, fillWidth, track.Height), 2);
            }
        }

        public static void ReadText(string text)
        {
            ProcessStartInfo startInfo = new ProcessStartInfo();
            startInfo.FileName = "PowerShell.exe";
            startInfo.Arguments = $"-Command \"Add-Type -AssemblyName System.Speech; (New-Object System.Speech.Synthesis.SpeechSynthesizer).Speak('{text}')\"";
            startInfo.CreateNoWindow = true;
            Process.Start(startInfo);
        }


        public void RunToast(string text, ToastIcon? icon = null)
        {

            // Fn+Win only sends a plain "Win-Lock Toggle" message: track On/Off here and give it an icon
            if (icon is null && text == Properties.Strings.WinLockToggle)
            {
                bool winLock = !AppConfig.Is("win_lock");
                AppConfig.Set("win_lock", winLock ? 1 : 0);
                text = winLock ? "Win-Lock On" : "Win-Lock Off";
                icon = winLock ? ToastIcon.WinLockOn : ToastIcon.WinLockOff;
            }

            if (icon == ToastIcon.ModeBalanced) text = "Performance";

            if (AppConfig.Is("disable_osd")) return;

            Program.settingsForm.Invoke(delegate
            {
                //Hide();
                timer.Stop();

                toastText = text;
                toastIcon = icon;

                nint dpiContext = User32.SetThreadDpiAwarenessContext(User32.DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

                Screen screen1 = Screen.FromHandle(Handle);

                Width = MeasureWidth();
                Height = MeasureHeight();
                X = (screen1.Bounds.Width - Width) / 2;
                Y = screen1.Bounds.Height - 200 - Height;

                Show();
                User32.SetThreadDpiAwarenessContext(dpiContext);

                timer.Start();

                //if (AppConfig.Is("narrator")) ReadText(text);

                Program.settingsForm.AccessibilityObject.RaiseAutomationNotification(
                    System.Windows.Forms.Automation.AutomationNotificationKind.ActionCompleted,
                    System.Windows.Forms.Automation.AutomationNotificationProcessing.MostRecent,
                    text);

            });

        }

        private void timer_Tick(object? sender, EventArgs e)
        {
            //Debug.WriteLine("Toast end");
            Hide();
            timer.Stop();
        }
    }
}