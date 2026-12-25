using System;
using Goosic.Windows.Presentation;
using Xunit;

namespace Goosic.Windows.Tests;

public class ChristmasRulesTests
{
    [Fact]
    public void ItOpensOnceAYearFromChristmasEve()
    {
        Assert.Equal(0, ChristmasRules.GreetingDue(new DateOnly(2026, 12, 23), 0));
        Assert.Equal(2026, ChristmasRules.GreetingDue(new DateOnly(2026, 12, 24), 0));
        Assert.Equal(2026, ChristmasRules.GreetingDue(new DateOnly(2026, 12, 31), 2025));
        Assert.Equal(0, ChristmasRules.GreetingDue(new DateOnly(2026, 12, 25), 2026));
    }

    [Fact]
    public void TheSettingsOfferItUntilTwelfthNight()
    {
        Assert.False(ChristmasRules.GreetingOffered(new DateOnly(2026, 11, 30)));
        Assert.True(ChristmasRules.GreetingOffered(new DateOnly(2026, 12, 1)));
        Assert.True(ChristmasRules.GreetingOffered(new DateOnly(2027, 1, 6)));
        Assert.False(ChristmasRules.GreetingOffered(new DateOnly(2027, 1, 7)));
    }

    [Theory]
    [InlineData(null)]
    [InlineData("Christmas")]
    [InlineData("2026-13-01")]
    public void ADateThatIsNotOneIsIgnored(string? named)
    {
        var now = new DateTime(2026, 7, 4, 12, 0, 0);
        Assert.Equal(new DateOnly(2026, 7, 4), ChristmasRules.Today(now, named));
        Assert.Equal(new DateOnly(2026, 12, 25), ChristmasRules.Today(now, "2026-12-25"));
    }
}
