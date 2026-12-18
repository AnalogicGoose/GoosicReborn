using System;
using System.Buffers.Binary;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;

namespace Goosic.Windows.Service;

/// <summary>What Discord shows while a song plays.</summary>
internal sealed record DiscordActivity(string Title, string Artist, string? Album, string? ArtworkUrl,
    DateTimeOffset? Started, DateTimeOffset? Ends);

/// <summary>
/// Shows the playing song on the listener's Discord profile, through the Discord app's local IPC
/// pipe (<c>\\.\pipe\discord-ipc-N</c>).
/// </summary>
/// <remarks>
/// <para>
/// Nothing leaves this machine from here: the Discord desktop app, already signed in, publishes
/// the status. No token, cookie, or account detail is read or sent — only the song's title,
/// artist, album, cover address and times, and only while the listener has this turned on.
/// </para>
/// <para>
/// Discord identifies a program by an application id registered on its developer portal; the
/// name shown ("Listening to Goosic") is that application's name. The id is public -- every
/// client that shows a status sends it -- so it lives here rather than in a secret store.
/// </para>
/// <para>
/// Updates are coalesced: the latest one wins and is sent at most every few seconds, because
/// Discord ignores a client that changes its status faster than about five times in twenty.
/// When Discord is not open yet, the song is kept and offered again every few seconds until
/// Discord answers or a newer change replaces it, so opening Discord after Goosic still shows it.
/// </para>
/// </remarks>
internal sealed class DiscordPresence : IDisposable
{
    /// <summary>The Goosic application on Discord's developer portal.</summary>
    internal const string ApplicationId = "1526113133570293800";

    internal static bool Available => ApplicationId.Length > 0;

    private static readonly TimeSpan MinimumInterval = TimeSpan.FromSeconds(4);
    /// <summary>How long to wait before offering a song again to a Discord that did not answer.</summary>
    private static readonly TimeSpan RetryInterval = TimeSpan.FromSeconds(15);
    private readonly SemaphoreSlim _wake = new(0);
    private readonly CancellationTokenSource _stop = new();
    private readonly object _gate = new();
    private (bool Pending, DiscordActivity? Activity) _latest;
    private NamedPipeClientStream? _pipe;

    internal DiscordPresence()
    {
        if (Available)
        {
            _ = Task.Run(RunAsync);
        }
    }

    /// <summary>Shows a song, or clears the status when <paramref name="activity"/> is null.</summary>
    internal void Update(DiscordActivity? activity)
    {
        lock (_gate)
        {
            _latest = (true, activity);
        }

        _wake.Release();
    }

    private async Task RunAsync()
    {
        var cancel = _stop.Token;
        var retrying = false;
        while (!cancel.IsCancellationRequested)
        {
            DiscordActivity? activity = null;
            try
            {
                if (retrying)
                {
                    // Discord did not answer: offer the song again after a while, or sooner if a
                    // newer change arrives.
                    await _wake.WaitAsync(RetryInterval, cancel).ConfigureAwait(false);
                }
                else
                {
                    await _wake.WaitAsync(cancel).ConfigureAwait(false);
                }

                // Let a burst of changes (skip, skip, skip) settle into the one that stays.
                await Task.Delay(MinimumInterval, cancel).ConfigureAwait(false);

                // Take the wake-ups before the change they announce, so a change that arrives
                // after this point keeps its own wake-up and is sent on the next turn.
                while (_wake.CurrentCount > 0)
                {
                    await _wake.WaitAsync(cancel).ConfigureAwait(false);
                }

                lock (_gate)
                {
                    if (!_latest.Pending)
                    {
                        retrying = false;
                        continue;
                    }

                    activity = _latest.Activity;
                    _latest = (false, null);
                }

                var sent = await SendAsync(activity, cancel).ConfigureAwait(false);
                retrying = !sent && Keep(activity);
            }
            catch (OperationCanceledException)
            {
                return;
            }
            catch (Exception error)
            {
                // Discord is closed or restarted, or refused the pipe. Nothing here may end the
                // loop, or the status would stop for the rest of the session.
                BridgeLog.Write($"discord status not sent: {error.GetType().Name}");
                _pipe?.Dispose();
                _pipe = null;
                retrying = Keep(activity);
            }
        }
    }

    /// <summary>Keeps a song that Discord did not take, unless a newer change already replaced it.</summary>
    private bool Keep(DiscordActivity? activity)
    {
        if (activity is null)
        {
            return false;
        }

        lock (_gate)
        {
            if (!_latest.Pending)
            {
                _latest = (true, activity);
            }
        }

        return true;
    }

    /// <summary>Sends one status, and says whether Discord took it.</summary>
    private async Task<bool> SendAsync(DiscordActivity? activity, CancellationToken cancel)
    {
        if (_pipe is { } kept)
        {
            try
            {
                await SendOnAsync(kept, activity, cancel).ConfigureAwait(false);
                return true;
            }
            catch (Exception error) when (error is not OperationCanceledException)
            {
                // A pipe kept from earlier goes stale when Discord restarts; try a fresh one once.
                BridgeLog.Write($"discord pipe went stale: {error.GetType().Name}");
                kept.Dispose();
                _pipe = null;
            }
        }

        var pipe = await ConnectAsync(cancel).ConfigureAwait(false);
        if (pipe is null)
        {
            return false;
        }

        await SendOnAsync(pipe, activity, cancel).ConfigureAwait(false);
        return true;
    }

    private static async Task SendOnAsync(Stream pipe, DiscordActivity? activity, CancellationToken cancel)
    {
        var payload = new JsonObject
        {
            ["cmd"] = "SET_ACTIVITY",
            ["nonce"] = Guid.NewGuid().ToString(),
            ["args"] = new JsonObject
            {
                ["pid"] = Environment.ProcessId,
                ["activity"] = activity is null ? null : Describe(activity),
            },
        };
        await WriteFrameAsync(pipe, 1, payload, cancel).ConfigureAwait(false);
        await ReadFrameAsync(pipe, cancel, activity is null ? "cleared" : "status").ConfigureAwait(false);
    }

    private static JsonObject Describe(DiscordActivity activity)
    {
        var description = new JsonObject
        {
            // 2 is "Listening to", the way music players appear.
            ["type"] = 2,
            ["details"] = Field(activity.Title),
            ["state"] = Field(activity.Artist.Length > 0 ? activity.Artist : "Goosic"),
        };
        if (activity.Started is { } started)
        {
            var timestamps = new JsonObject { ["start"] = started.ToUnixTimeMilliseconds() };
            if (activity.Ends is { } ends)
            {
                timestamps["end"] = ends.ToUnixTimeMilliseconds();
            }

            description["timestamps"] = timestamps;
        }

        if (activity.ArtworkUrl is { } artwork && artwork.StartsWith("https://", StringComparison.Ordinal))
        {
            description["assets"] = new JsonObject
            {
                ["large_image"] = artwork,
                ["large_text"] = Field(activity.Album ?? activity.Title),
            };
        }

        return description;
    }

    /// <summary>Discord refuses a text field shorter than two or longer than 128 characters.</summary>
    private static string Field(string text)
    {
        text = text.Trim();
        if (text.Length > 128)
        {
            text = text[..127] + "…";
        }

        return text.Length < 2 ? text.PadRight(2, '⠀') : text;
    }

    private async Task<NamedPipeClientStream?> ConnectAsync(CancellationToken cancel)
    {
        for (var index = 0; index < 10; index++)
        {
            var pipe = new NamedPipeClientStream(".", $"discord-ipc-{index}", PipeDirection.InOut, PipeOptions.Asynchronous);
            try
            {
                await pipe.ConnectAsync(200, cancel).ConfigureAwait(false);
                await WriteFrameAsync(pipe, 0, new JsonObject { ["v"] = 1, ["client_id"] = ApplicationId }, cancel)
                    .ConfigureAwait(false);
                await ReadFrameAsync(pipe, cancel, "connected").ConfigureAwait(false);
                _pipe = pipe;
                return pipe;
            }
            catch (Exception error) when (error is not OperationCanceledException)
            {
                // Not Discord's pipe, a Discord running as another user, or one that went away.
                pipe.Dispose();
            }
        }

        return null;
    }

    private static async Task WriteFrameAsync(Stream pipe, int opcode, JsonObject body, CancellationToken cancel)
    {
        var json = Encoding.UTF8.GetBytes(body.ToJsonString());
        var frame = new byte[8 + json.Length];
        BinaryPrimitives.WriteInt32LittleEndian(frame, opcode);
        BinaryPrimitives.WriteInt32LittleEndian(frame.AsSpan(4), json.Length);
        json.CopyTo(frame, 8);
        await pipe.WriteAsync(frame, cancel).ConfigureAwait(false);
        await pipe.FlushAsync(cancel).ConfigureAwait(false);
    }

    private static async Task ReadFrameAsync(Stream pipe, CancellationToken cancel, string step)
    {
        var header = new byte[8];
        await pipe.ReadExactlyAsync(header, cancel).ConfigureAwait(false);
        var length = BinaryPrimitives.ReadInt32LittleEndian(header.AsSpan(4));
        if (length is < 0 or > 64 * 1024)
        {
            throw new InvalidDataException("Discord sent an implausible frame.");
        }

        var body = new byte[length];
        await pipe.ReadExactlyAsync(body, cancel).ConfigureAwait(false);

        // Only the event name and an error's message are logged: Discord's READY answer also
        // describes the signed-in Discord user, which has no business in Goosic's log.
        try
        {
            var reply = JsonNode.Parse(body);
            var evt = reply?["evt"]?.GetValue<string>() ?? "reply";
            var message = evt == "ERROR" ? " " + (reply?["data"]?["message"]?.GetValue<string>() ?? "") : "";
            BridgeLog.Write($"discord {step}: {evt}{message}");
        }
        catch (System.Text.Json.JsonException)
        {
            BridgeLog.Write($"discord {step}: unreadable reply");
        }
    }

    public void Dispose()
    {
        _stop.Cancel();
        _pipe?.Dispose();
    }
}
