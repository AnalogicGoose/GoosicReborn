using System;
using System.Runtime.InteropServices;

namespace Goosic.Windows.Presentation;

/// <summary>What <see cref="StallWatch"/> asks of the player after a sample.</summary>
internal enum StallActionKind
{
    /// <summary>Nothing to do.</summary>
    Nothing,

    /// <summary>The clock froze while playing: seek to where it stopped, which restarts the stream.</summary>
    Reseek,

    /// <summary>Seeking did not help: load the same song again and seek back once it plays.</summary>
    Reload,

    /// <summary>The page stopped delivering the song: say so, and stop showing it as loading.</summary>
    SayStopped,

    /// <summary>The song is moving again: take that sentence away.</summary>
    Recovered,
}

/// <summary>One answer from <see cref="StallWatch.Observe"/>.</summary>
/// <param name="Kind">What to do.</param>
/// <param name="Position">Where to seek for <see cref="StallActionKind.Reseek"/>, or where to resume after
/// <see cref="StallActionKind.Reload"/>; null starts the reload over from the beginning.</param>
internal readonly record struct StallAction(StallActionKind Kind, double? Position);

/// <summary>
/// Watches the playing song for a stall and recovers it before telling the listener.
/// </summary>
/// <remarks>
/// The official page sometimes stops delivering a song partway through while still reporting
/// "playing": the clock freezes and the player spun forever. The rule lives in
/// goosic-shell-support, which Linux and the Mac use too: after a twelve-second freeze it seeks in
/// place, up to twice, then loads the song again once at the same position, and only then says the
/// song stopped. An advertisement's stall is only reported.
/// </remarks>
internal sealed class StallWatch : IDisposable
{
    private const string Library = "goosic_shell_support_ffi";

    [DllImport(Library, EntryPoint = "goosic_stall_watch_new")]
    private static extern IntPtr NewRaw();

    [DllImport(Library, EntryPoint = "goosic_stall_watch_free")]
    private static extern void FreeRaw(IntPtr watch);

    [DllImport(Library, EntryPoint = "goosic_stall_watch_begin_load")]
    private static extern void BeginLoadRaw(IntPtr watch, [MarshalAs(UnmanagedType.I1)] bool newSong);

    [DllImport(Library, EntryPoint = "goosic_stall_watch_observe")]
    private static extern byte ObserveRaw(
        IntPtr watch,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string state,
        double position,
        double duration,
        [MarshalAs(UnmanagedType.I1)] bool isAdvertisement,
        [MarshalAs(UnmanagedType.I1)] bool listenerPaused,
        [MarshalAs(UnmanagedType.I1)] bool pauseRequested,
        out double positionOut);

    [DllImport(Library, EntryPoint = "goosic_stall_watch_message")]
    private static extern IntPtr MessageRaw(IntPtr watch, [MarshalAs(UnmanagedType.I1)] bool isAdvertisement);

    [DllImport(Library, EntryPoint = "goosic_string_free")]
    private static extern void StringFree(IntPtr value);

    private IntPtr _handle = NewRaw();

    /// <summary>
    /// Starts watching a load. <paramref name="newSong"/> is false only for the reload this watch
    /// asked for, which keeps the song's recovery so it is not retried forever.
    /// </summary>
    internal void BeginLoad(bool newSong) => BeginLoadRaw(_handle, newSong);

    /// <summary>Feeds one believed sample.</summary>
    internal StallAction Observe(string state, double position, double duration, bool isAdvertisement, bool listenerPaused)
    {
        var answer = ObserveRaw(_handle, state, position, duration, isAdvertisement, listenerPaused, false, out var at);
        return answer switch
        {
            1 => new StallAction(StallActionKind.Reseek, at),
            2 => new StallAction(StallActionKind.Reload, at > 0 ? at : null),
            3 => new StallAction(StallActionKind.SayStopped, null),
            4 => new StallAction(StallActionKind.Recovered, null),
            _ => new StallAction(StallActionKind.Nothing, null),
        };
    }

    /// <summary>The sentence for a song the page stopped delivering, or null while it is still being recovered.</summary>
    internal string? Message(bool isAdvertisement)
    {
        var value = MessageRaw(_handle, isAdvertisement);
        if (value == IntPtr.Zero)
        {
            return null;
        }

        try
        {
            return Marshal.PtrToStringUTF8(value);
        }
        finally
        {
            StringFree(value);
        }
    }

    public void Dispose()
    {
        if (_handle != IntPtr.Zero)
        {
            FreeRaw(_handle);
            _handle = IntPtr.Zero;
        }
    }
}
