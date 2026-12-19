using System;
using System.Collections.Generic;
using Goosic.Windows.Presentation;
using Xunit;

namespace Goosic.Windows.Tests;

public class LyricsCadenceTests
{
    /// <summary>
    /// Feeds three seconds of a screen's frames, each up to 0.4 ms early or late, and returns the
    /// redraws in the last two seconds and every gap between them, in frames.
    /// </summary>
    private static (int Count, HashSet<int> Gaps) Run(int hertz, int seed)
    {
        var random = new Random(seed);
        var cadence = new LyricsCadence();
        var count = 0;
        var gaps = new HashSet<int>();
        int? previous = null;
        for (var frame = 0; frame < 3 * hertz; frame++)
        {
            var seconds = frame / (double)hertz + (random.NextDouble() - 0.5) * 0.0008;
            if (!cadence.Next(TimeSpan.FromSeconds(seconds)) || frame < hertz)
            {
                continue;
            }

            if (previous is { } last)
            {
                gaps.Add(frame - last);
            }

            previous = frame;
            count++;
        }

        return (count, gaps);
    }

    [Theory]
    [InlineData(60)]
    [InlineData(75)]
    [InlineData(90)]
    [InlineData(100)]
    public void UpToAHundredHertzEveryFrameStillRedraws(int hertz)
    {
        for (var seed = 0; seed < 50; seed++)
        {
            var (count, gaps) = Run(hertz, seed);
            Assert.Equal(2 * hertz, count);
            Assert.Equal(1, Assert.Single(gaps));
        }
    }

    [Theory]
    [InlineData(120, 2)]
    [InlineData(144, 2)]
    [InlineData(165, 2)]
    [InlineData(240, 3)]
    public void FasterScreensRedrawOnAnEvenStrideOfWholeFrames(int hertz, int stride)
    {
        for (var seed = 0; seed < 50; seed++)
        {
            var (count, gaps) = Run(hertz, seed);
            Assert.Equal(stride, Assert.Single(gaps));
            Assert.InRange(count, 2 * hertz / stride - 1, 2 * hertz / stride + 1);
        }
    }

    [Fact]
    public void ADroppedFrameCountsTowardTheStride()
    {
        var cadence = new LyricsCadence();
        var period = 1.0 / 120;
        var frame = 0;
        for (; frame <= LyricsCadence.Warmup; frame++)
        {
            Assert.True(cadence.Next(TimeSpan.FromSeconds(frame * period)));
        }

        Assert.Equal(2, cadence.Stride);
        // The next frame is skipped, the one after drawn; then the system drops a frame, and the
        // frame after the gap is drawn on time rather than waiting a further frame.
        Assert.False(cadence.Next(TimeSpan.FromSeconds(frame++ * period)));
        Assert.True(cadence.Next(TimeSpan.FromSeconds(frame++ * period)));
        frame++;
        Assert.True(cadence.Next(TimeSpan.FromSeconds(frame * period)));
    }

    [Fact]
    public void TheSameFrameReportedTwiceIsNotDrawnTwice()
    {
        var cadence = new LyricsCadence();
        Assert.True(cadence.Next(TimeSpan.FromSeconds(1)));
        Assert.False(cadence.Next(TimeSpan.FromSeconds(1)));
    }
}
