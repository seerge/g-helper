using GHelper.Helpers;
using System.Drawing;
using System.Drawing.Imaging;
using Xunit;

namespace GHelper.Tests
{
    public class ScreenAmbientProcessorTests
    {
        private static byte[] CreateSolidBgraBuffer(int width, int height, byte r, byte g, byte b)
        {
            byte[] buffer = new byte[width * height * 4];
            for (int i = 0; i < buffer.Length; i += 4)
            {
                buffer[i] = b;
                buffer[i + 1] = g;
                buffer[i + 2] = r;
                buffer[i + 3] = 255;
            }
            return buffer;
        }

        [Fact]
        public void ProcessBgraBuffer_PureBlue_ReturnsIntenseBlue()
        {
            const int width = 128;
            const int height = 128;
            byte[] buffer = CreateSolidBgraBuffer(width, height, r: 0, g: 0, b: 255);

            Color result = ScreenAmbientProcessor.ProcessBgraBuffer(buffer, width, height, width * 4);

            Assert.Equal(0, result.R);
            Assert.Equal(0, result.G);
            Assert.Equal(255, result.B);
        }

        [Fact]
        public void ProcessBgraBuffer_Monotone95Black5SaturatedRed_UsesHistogramAndEnforcesMinBrightness()
        {
            // 320x320 at SAMPLE_STEP=8 => 40x40 = 1600 sampled pixels.
            // Bottom 2 rows of 8px blocks (16px height => y = 304..319) = 2/40 = 5% => 80 sampled pixels (>= 50).
            // Mean saturation = 80 / 1600 = 0.05 < MONO_THRESHOLD (0.08).
            const int width = 320;
            const int height = 320;
            int stride = width * 4;
            byte[] buffer = CreateSolidBgraBuffer(width, height, r: 0, g: 0, b: 0);

            int redStartY = (height * 95) / 100; // y = 304
            for (int y = redStartY; y < height; y++)
            {
                for (int x = 0; x < width; x++)
                {
                    int idx = y * stride + x * 4;
                    buffer[idx] = 0;      // B
                    buffer[idx + 1] = 0;  // G
                    buffer[idx + 2] = 50; // R (v = 50/255 ~= 0.196 < 0.4, s = 1.0)
                    buffer[idx + 3] = 255;
                }
            }

            Color result = ScreenAmbientProcessor.ProcessBgraBuffer(buffer, width, height, stride);

            // Minimum brightness >= 0.4 => max channel >= round(0.4 * 255) = 102
            int maxChannel = Math.Max(result.R, Math.Max(result.G, result.B));
            Assert.True(maxChannel >= 102, $"Expected minimum brightness >= 0.4 (102), got R={result.R}, G={result.G}, B={result.B}");
            Assert.True(result.R > result.G && result.R > result.B, $"Expected dominant red, got R={result.R}, G={result.G}, B={result.B}");
        }

        [Fact]
        public void ProcessBgraBuffer_AllBlack_FallsBackSafelyWithoutNaN()
        {
            const int width = 160;
            const int height = 160;
            byte[] buffer = CreateSolidBgraBuffer(width, height, r: 0, g: 0, b: 0);

            Color result = ScreenAmbientProcessor.ProcessBgraBuffer(buffer, width, height, width * 4);

            Assert.Equal(0, result.R);
            Assert.Equal(0, result.G);
            Assert.Equal(0, result.B);
        }

        [Fact]
        public void ProcessBgraBuffer_AllGray_FallsBackSafelyWithoutNaN()
        {
            const int width = 160;
            const int height = 160;
            byte[] buffer = CreateSolidBgraBuffer(width, height, r: 128, g: 128, b: 128);

            Color result = ScreenAmbientProcessor.ProcessBgraBuffer(buffer, width, height, width * 4);

            Assert.Equal(128, result.R);
            Assert.Equal(128, result.G);
            Assert.Equal(128, result.B);
        }

        [Fact]
        public void ProcessBgraBuffer_MonotoneBelow50SaturatedPixels_FallsBackToBranchB()
        {
            const int width = 160;
            const int height = 160;
            int stride = width * 4;
            byte[] buffer = CreateSolidBgraBuffer(width, height, r: 0, g: 0, b: 0);

            // Set 10 sampled pixels to red (< 50 threshold)
            for (int i = 0; i < 10; i++)
            {
                int idx = (i * ScreenAmbientProcessor.SAMPLE_STEP) * 4;
                buffer[idx] = 0;
                buffer[idx + 1] = 0;
                buffer[idx + 2] = 200;
                buffer[idx + 3] = 255;
            }

            Color result = ScreenAmbientProcessor.ProcessBgraBuffer(buffer, width, height, stride);

            Assert.True(result.R >= result.G && result.R >= result.B);
        }

        [Fact]
        public void TryUpdate_RespectsMinDeltaThreshold()
        {
            var processor = new ScreenAmbientProcessor();
            Color initial = Color.FromArgb(100, 100, 100);

            // First color always triggers update
            Assert.True(processor.TryUpdate(initial, out Color applied1));
            Assert.Equal(initial, applied1);

            // Delta = 9.0 (< 10.0) should NOT trigger update
            Color smallDelta1 = Color.FromArgb(109, 100, 100);
            Assert.False(processor.TryUpdate(smallDelta1, out _));
            Assert.Equal(initial, processor.PreviousColor);

            // Delta = sqrt(5^2 + 5^2 + 5^2) ~= 8.66 (< 10.0) should NOT trigger update
            Color smallDelta2 = Color.FromArgb(105, 105, 105);
            Assert.False(processor.TryUpdate(smallDelta2, out _));
            Assert.Equal(initial, processor.PreviousColor);

            // Delta = 10.0 (>= 10.0) SHOULD trigger update
            Color exactThreshold = Color.FromArgb(110, 100, 100);
            Assert.True(processor.TryUpdate(exactThreshold, out Color applied2));
            Assert.Equal(exactThreshold, applied2);
            Assert.Equal(exactThreshold, processor.PreviousColor);
        }

        [Fact]
        public void ProcessBitmap_MatchesProcessBgraBuffer()
        {
            const int width = 64;
            const int height = 64;
            using var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb);
            using (var g = Graphics.FromImage(bitmap))
            {
                g.Clear(Color.FromArgb(40, 180, 90));
            }

            Color fromBitmap = ScreenAmbientProcessor.ProcessBitmap(bitmap);
            byte[] buffer = CreateSolidBgraBuffer(width, height, r: 40, g: 180, b: 90);
            Color fromBuffer = ScreenAmbientProcessor.ProcessBgraBuffer(buffer, width, height, width * 4);

            Assert.Equal(fromBuffer, fromBitmap);
        }
    }
}
