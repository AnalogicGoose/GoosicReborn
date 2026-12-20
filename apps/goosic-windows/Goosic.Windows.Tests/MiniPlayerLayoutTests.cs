using Goosic.Windows.Presentation;
using Xunit;

namespace Goosic.Windows.Tests;

public class MiniPlayerLayoutTests
{
    [Fact]
    public void TheCardAloneIsTheCollapsedHeight()
    {
        Assert.Equal(MiniPlayerLayout.CollapsedHeight, MiniPlayerLayout.Height(expanded: false, remembered: 700));
    }

    [Fact]
    public void AFirstPaneOpensAtTheDefaultHeight()
    {
        Assert.Equal(MiniPlayerLayout.DefaultExpandedHeight, MiniPlayerLayout.Height(expanded: true, remembered: 0));
    }

    [Fact]
    public void APaneReopensAtTheHeightItWasLeftAt()
    {
        Assert.Equal(640, MiniPlayerLayout.Height(expanded: true, remembered: 640));
    }

    [Fact]
    public void APaneNeverOpensShorterThanItsMinimum()
    {
        Assert.Equal(MiniPlayerLayout.ExpandedMinimumHeight, MiniPlayerLayout.Height(expanded: true, remembered: 200));
    }

    [Theory]
    [InlineData(-1, 154)]
    [InlineData(0, 154)]
    [InlineData(1, 560)]
    [InlineData(2, 560)]
    public void AResizeStartsAndEndsWhereItShould(double progress, double expected)
    {
        Assert.Equal(expected, MiniPlayerLayout.Step(154, 560, progress), 6);
    }

    [Fact]
    public void AResizeEasesOut()
    {
        var half = MiniPlayerLayout.Step(154, 560, 0.5);
        Assert.True(half > (154 + 560) / 2.0, "more than half the distance is covered by half the time");
        Assert.True(MiniPlayerLayout.Step(560, 154, 0.5) < (154 + 560) / 2.0);
    }
}
