using System;
using System.Linq;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Goosic.Windows.Service;

namespace Goosic.Windows.ViewModels;

/// <summary>
/// The queue kept between launches.
/// </summary>
/// <remarks>
/// The queue is written a few seconds after it changes and again when Goosic exits, and is put
/// back at the next launch positioned on the song it was on, without playing: the first sound
/// still waits for the listener and Rust's lease. The file's rules are the shared ones in
/// <c>goosic_shell_support::saved_queue</c>, and the engine takes the queue back through its
/// <c>restore</c> command, as the GTK and Mac shells do.
/// </remarks>
public sealed partial class ShellViewModel
{
    /// <summary>
    /// What the file last said, as <see cref="QueueVersion"/> counts it. Null until last run's
    /// queue has been restored, because writing before then would replace it with an empty one.
    /// </summary>
    private (ulong Revision, ulong? Entry)? _writtenQueue;

    /// <summary>
    /// The account the queue was built under, or null for the guest. This window keeps its queue
    /// across an account switch, so the queue is saved as its builder's, and not at all while
    /// another account is active: one person's rows must never come back in another's queue.
    /// </summary>
    private string? _queueOwner;

    /// <summary>Whether an accounts snapshot has been read, so the active account is known.</summary>
    private bool _accountsKnown;

    private int _queueSaveGeneration;

    /// <summary>Play starts the entry a restored queue is on, before anything has been loaded.</summary>
    public bool CanPlayOrResume => HasPlayback || HasNowPlayingEntry;

    /// <summary>
    /// Changes whenever what would be written changes: the queue's contents and order, which the
    /// engine's revision counts, or the entry it is on, which the revision does not.
    /// </summary>
    private (ulong Revision, ulong? Entry) QueueVersion()
    {
        var snapshot = _snapshot;
        if (snapshot is null)
        {
            return (0, null);
        }

        ulong? entry = snapshot.Current is int index && index < snapshot.Entries.Count ? snapshot.Entries[index] : null;
        return (snapshot.Revision, entry);
    }

    /// <summary>
    /// Notes who a new queue belongs to: one that replaced the last (a launch, a radio, a
    /// restore) or one that grew from nothing.
    /// </summary>
    private void NoteQueueOwner(JsonObject command, bool wasEmpty, QueueOutcome outcome)
    {
        var replaced = command["type"]?.GetValue<string>() is "launch" or "startRadio" or "restore";
        if (outcome.Added.Count > 0 && (replaced || wasEmpty))
        {
            _queueOwner = _activeAccount?.Id;
        }
    }

    /// <summary>Puts last run's queue back, once, after the accounts are first read.</summary>
    internal void RestoreSavedQueue()
    {
        if (_writtenQueue is not null || !_accountsKnown)
        {
            return;
        }

        var account = _activeAccount?.Id;
        try
        {
            if (SavedQueueFile.Read() is { } text
                && SharedQueue.SavedQueueRestore(text, account) is { } saved
                && saved["tracks"] is JsonArray rows)
            {
                var carried = rows.OfType<JsonObject>().Select(row => new TrackViewModel(row)).ToList();
                var tracks = new JsonArray(carried.Select(track => (JsonNode?)TrackJson(track)).ToArray());
                Dispatch(
                    Command(
                        "restore",
                        ("tracks", tracks),
                        ("current", saved["current"]?.DeepClone()),
                        ("sourceTitle", saved["sourceTitle"]?.DeepClone()),
                        ("sourceKey", saved["sourceKey"]?.DeepClone())),
                    carried);
                LoadQueueArtwork();
            }
        }
        catch (Exception error) when (error is InvalidOperationException or DllNotFoundException or EntryPointNotFoundException)
        {
            BridgeLog.Write("saved queue: could not restore: " + error.Message);
        }

        // Whatever was read, this run's queue is now the one to keep. A file that was refused is
        // replaced the next time the queue changes.
        _writtenQueue = QueueVersion();
    }

    /// <summary>Writes the queue a few seconds after the last change, so a burst of edits is one write.</summary>
    private async void SaveQueueSoon()
    {
        if (_writtenQueue is not { } written || written == QueueVersion())
        {
            return;
        }

        var generation = ++_queueSaveGeneration;
        await Task.Delay(TimeSpan.FromSeconds(3)).ConfigureAwait(true);
        if (generation == _queueSaveGeneration)
        {
            SaveQueueNow();
        }
    }

    /// <summary>Writes the queue now if it changed since the last write, as on exit.</summary>
    internal void SaveQueueNow()
    {
        if (_writtenQueue is not { } written)
        {
            return;
        }

        var version = QueueVersion();
        if (version == written)
        {
            return;
        }

        string? text = null;
        if (Queue.Count > 0)
        {
            if (_activeAccount?.Id != _queueOwner)
            {
                return;
            }

            var index = _current is null ? 0 : Math.Max(0, Queue.IndexOf(_current));
            var rows = new JsonArray(Queue.Select(track => (JsonNode?)track.SavedJson()).ToArray());
            try
            {
                text = SharedQueue.SavedQueueText(_queueOwner, rows, index, _snapshot?.SourceTitle, _snapshot?.SourceKey);
            }
            catch (Exception error) when (error is InvalidOperationException or DllNotFoundException or EntryPointNotFoundException)
            {
                BridgeLog.Write("saved queue: could not encode: " + error.Message);
                return;
            }
        }

        if (SavedQueueFile.Write(text))
        {
            _writtenQueue = version;
        }
    }
}
