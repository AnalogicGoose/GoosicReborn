using Goosic.Windows.Presentation;
using Xunit;

namespace Goosic.Windows.Tests;

public class StallWatchTests
{
    [Fact]
    public void A_song_that_is_playing_needs_nothing()
    {
        using var watch = new StallWatch();
        watch.BeginLoad(newSong: true);
        Assert.Equal(StallActionKind.Nothing, watch.Observe("playing", 1, 200, false, false).Kind);
        Assert.Equal(StallActionKind.Nothing, watch.Observe("playing", 2, 200, false, false).Kind);
    }

    [Fact]
    public void Nothing_is_said_before_the_song_stops()
    {
        using var watch = new StallWatch();
        watch.BeginLoad(newSong: true);
        watch.Observe("playing", 30, 200, false, false);
        Assert.Null(watch.Message(false));
    }
}
