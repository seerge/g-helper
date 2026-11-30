using System.Drawing.Imaging;
using System.Runtime.CompilerServices;

namespace GHelper.Helpers
{
    public sealed class ScreenAmbientProcessor : IDisposable
    {
        public const int SAMPLE_STEP = 8;
        public const double MIN_DELTA = 10.0;
        public const float SATURATION_BOOST = 1.6f;
        public const float BRIGHTNESS = 1.0f;
        public const float MONO_THRESHOLD = 0.08f;
        public const float MIN_SAT_FOR_HUE = 0.15f;
        public const int TARGET_FPS = 60;

        private const int HueBins = 36;
        private const int MinSaturatedPixelsForHistogram = 50;

        private Color? _prevColor;
        private Bitmap? _captureBitmap;
        private Graphics? _captureGraphics;
        private Size _captureSize;

        public Color? PreviousColor => _prevColor;

        public void Reset() => _prevColor = null;

        public bool TryUpdate(Color nextColor, out Color colorToApply)
        {
            if (_prevColor is null || ColorDistance(_prevColor.Value, nextColor) >= MIN_DELTA)
            {
                _prevColor = nextColor;
                colorToApply = nextColor;
                return true;
            }

            colorToApply = _prevColor.Value;
            return false;
        }

        public static double ColorDistance(Color a, Color b)
        {
            int dr = a.R - b.R;
            int dg = a.G - b.G;
            int db = a.B - b.B;
            return Math.Sqrt((double)(dr * dr + dg * dg + db * db));
        }

        public Color? CapturePrimaryScreenColor()
        {
            Screen? screen = Screen.PrimaryScreen;
            if (screen is null) return null;

            Rectangle bounds = screen.Bounds;
            if (bounds.Width <= 0 || bounds.Height <= 0) return null;

            if (_captureBitmap is null || _captureGraphics is null || _captureSize != bounds.Size)
            {
                DisposeCaptureBuffers();
                _captureBitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format32bppArgb);
                _captureGraphics = Graphics.FromImage(_captureBitmap);
                _captureSize = bounds.Size;
            }

            try
            {
                _captureGraphics.CopyFromScreen(bounds.Location, Point.Empty, bounds.Size, CopyPixelOperation.SourceCopy);
                return ProcessBitmap(_captureBitmap);
            }
            catch
            {
                DisposeCaptureBuffers();
                throw;
            }
        }

        public static unsafe Color ProcessBitmap(Bitmap bitmap)
        {
            ArgumentNullException.ThrowIfNull(bitmap);
            if (bitmap.Width <= 0 || bitmap.Height <= 0) return Color.Black;

            Rectangle rect = new Rectangle(0, 0, bitmap.Width, bitmap.Height);
            BitmapData data = bitmap.LockBits(rect, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
            try
            {
                return ProcessBgraPointer((byte*)data.Scan0, bitmap.Width, bitmap.Height, data.Stride);
            }
            finally
            {
                bitmap.UnlockBits(data);
            }
        }

        public static unsafe Color ProcessBgraBuffer(ReadOnlySpan<byte> bgraBuffer, int width, int height, int stride)
        {
            if (width <= 0 || height <= 0 || bgraBuffer.IsEmpty) return Color.Black;
            if (stride < width * 4) throw new ArgumentOutOfRangeException(nameof(stride));
            long requiredBytes = (long)(height - 1) * stride + (long)width * 4;
            if (bgraBuffer.Length < requiredBytes) throw new ArgumentOutOfRangeException(nameof(bgraBuffer));

            fixed (byte* ptr = bgraBuffer)
            {
                return ProcessBgraPointer(ptr, width, height, stride);
            }
        }

        private static unsafe Color ProcessBgraPointer(byte* scan0, int width, int height, int stride)
        {
            if (scan0 == null || width <= 0 || height <= 0) return Color.Black;

            long sampleCount = 0;
            double sumSat = 0.0;
            double sumR = 0.0, sumG = 0.0, sumB = 0.0, sumW = 0.0;

            for (int y = 0; y < height; y += SAMPLE_STEP)
            {
                byte* row = scan0 + (long)y * stride;
                for (int x = 0; x < width; x += SAMPLE_STEP)
                {
                    ReadPixel(row + x * 4, out float r, out float g, out float b, out float s, out _, out _);

                    sumSat += s;
                    sampleCount++;

                    float w = s + 0.1f;
                    sumR += r * w;
                    sumG += g * w;
                    sumB += b * w;
                    sumW += w;
                }
            }

            if (sampleCount == 0 || sumW <= 0.0) return Color.Black;

            if ((float)(sumSat / sampleCount) < MONO_THRESHOLD)
            {
                Span<int> binCounts = stackalloc int[HueBins];
                Span<double> binSumS = stackalloc double[HueBins];
                Span<double> binSumV = stackalloc double[HueBins];
                int saturatedCount = 0;

                for (int y = 0; y < height; y += SAMPLE_STEP)
                {
                    byte* row = scan0 + (long)y * stride;
                    for (int x = 0; x < width; x += SAMPLE_STEP)
                    {
                        ReadPixel(row + x * 4, out float r, out float g, out float b, out float s, out float v, out float chroma);
                        if (s < MIN_SAT_FOR_HUE) continue;

                        float h = ComputeHue(r, g, b, v, chroma);
                        int bin = Math.Clamp((int)(h * HueBins), 0, HueBins - 1);

                        binCounts[bin]++;
                        binSumS[bin] += s;
                        binSumV[bin] += v;
                        saturatedCount++;
                    }
                }

                if (saturatedCount >= MinSaturatedPixelsForHistogram)
                {
                    int dominantBin = 0;
                    for (int i = 1; i < HueBins; i++)
                    {
                        if (binCounts[i] > binCounts[dominantBin])
                            dominantBin = i;
                    }

                    float dominantHue = (dominantBin + 0.5f) / HueBins;
                    float meanS = (float)(binSumS[dominantBin] / binCounts[dominantBin]);
                    float meanV = (float)(binSumV[dominantBin] / binCounts[dominantBin]);
                    float vAdjusted = MathF.Max(meanV, 0.4f);

                    var (monoR, monoG, monoB) = HsvToRgb(dominantHue, meanS, vAdjusted);
                    return AdjustColor(ToByte(monoR) / 255.0f, ToByte(monoG) / 255.0f, ToByte(monoB) / 255.0f);
                }
            }

            return AdjustColor(
                Math.Clamp((float)(sumR / sumW), 0.0f, 1.0f),
                Math.Clamp((float)(sumG / sumW), 0.0f, 1.0f),
                Math.Clamp((float)(sumB / sumW), 0.0f, 1.0f));
        }

        public static Color AdjustColor(float r, float g, float b)
        {
            float v = MathF.Max(r, MathF.Max(g, b));
            float minC = MathF.Min(r, MathF.Min(g, b));
            float chroma = v - minC;
            float s = v > 0.0f ? chroma / v : 0.0f;
            float h = ComputeHue(r, g, b, v, chroma);

            s = MathF.Min(1.0f, s * SATURATION_BOOST);
            v = MathF.Min(1.0f, v * BRIGHTNESS);

            var (adjR, adjG, adjB) = HsvToRgb(h, s, v);
            return Color.FromArgb(ToByte(adjR), ToByte(adjG), ToByte(adjB));
        }

        public static (float R, float G, float B) HsvToRgb(float h, float s, float v)
        {
            if (s <= 0.0f) return (v, v, v);

            h = WrapUnitInterval(h);
            float sector = h * 6.0f;
            int i = (int)MathF.Floor(sector);
            float f = sector - i;
            float p = v * (1.0f - s);
            float q = v * (1.0f - s * f);
            float t = v * (1.0f - s * (1.0f - f));

            return (i % 6) switch
            {
                0 => (v, t, p),
                1 => (q, v, p),
                2 => (p, v, t),
                3 => (p, q, v),
                4 => (t, p, v),
                _ => (v, p, q),
            };
        }

        [MethodImpl(MethodImplOptions.AggressiveInlining)]
        private static unsafe void ReadPixel(byte* px, out float r, out float g, out float b, out float s, out float v, out float chroma)
        {
            b = px[0] / 255.0f;
            g = px[1] / 255.0f;
            r = px[2] / 255.0f;

            v = MathF.Max(r, MathF.Max(g, b));
            float minC = MathF.Min(r, MathF.Min(g, b));
            chroma = v - minC;
            s = v > 0.0f ? chroma / v : 0.0f;
        }

        [MethodImpl(MethodImplOptions.AggressiveInlining)]
        private static float ComputeHue(float r, float g, float b, float v, float chroma)
        {
            if (chroma <= 0.0f) return 0.0f;

            float rawHue;
            if (v == r)
                rawHue = ((g - b) / chroma) % 6.0f;
            else if (v == g)
                rawHue = ((b - r) / chroma) + 2.0f;
            else
                rawHue = ((r - g) / chroma) + 4.0f;

            return WrapUnitInterval(rawHue / 6.0f);
        }

        [MethodImpl(MethodImplOptions.AggressiveInlining)]
        private static float WrapUnitInterval(float value)
        {
            float wrapped = ((value % 1.0f) + 1.0f) % 1.0f;
            return wrapped >= 1.0f ? 0.0f : wrapped;
        }

        [MethodImpl(MethodImplOptions.AggressiveInlining)]
        private static byte ToByte(float channel) => (byte)Math.Clamp((int)MathF.Round(channel * 255.0f), 0, 255);

        private void DisposeCaptureBuffers()
        {
            _captureGraphics?.Dispose();
            _captureGraphics = null;
            _captureBitmap?.Dispose();
            _captureBitmap = null;
            _captureSize = Size.Empty;
        }

        public void Dispose() => DisposeCaptureBuffers();
    }
}
