using System;
using System.Collections.Generic;
using System.Text;

namespace Goosic.Windows.Service;

/// <summary>
/// Finds whole NDJSON frames in a stream that arrives in whatever sizes the pipe felt like.
/// </summary>
/// <remarks>
/// A pipe read is not a message. One read can carry half a frame, three frames, or a single
/// byte, so the reader keeps what it has not yet been able to terminate and returns only the
/// lines it can see the end of. This mirrors <c>goosic-shell-support</c>'s <c>FrameReader</c>,
/// whose behaviour the protocol fixtures pin down.
///
/// The size limit is the other half of the job: a desynchronised pipe does not usually announce
/// itself, it just never sends the newline the reader is waiting for, and a buffer that grows
/// without bound turns that into an out-of-memory crash instead of an error anyone can read.
/// </remarks>
internal sealed class FrameReader
{
    /// <summary>The largest frame accepted before the stream is treated as desynchronised.</summary>
    /// <remarks>Matches the Rust reader's limit, so both refuse the same stream.</remarks>
    internal const int MaxFrameBytes = 8 * 1024 * 1024;

    /// <summary>The start of a frame whose newline has not arrived yet.</summary>
    private readonly StringBuilder _pending = new();

    /// <summary>Adds what a read produced and returns every frame now complete.</summary>
    /// <remarks>
    /// Only the new read is searched for newlines; what was held back is known to have none.
    /// This used to copy everything held into a new string on every read, so a large page
    /// arriving in many reads was copied over and over, and each copy past 85 KB landed on the
    /// large-object heap.
    /// </remarks>
    /// <exception cref="ServiceUnavailableException">The stream grew past <see cref="MaxFrameBytes"/>.</exception>
    internal IReadOnlyList<string> Append(string chunk)
    {
        var frames = new List<string>();
        var start = 0;
        while (true)
        {
            var newline = chunk.IndexOf('\n', start);
            if (newline < 0)
            {
                break;
            }

            if (_pending.Length + (newline - start) > MaxFrameBytes)
            {
                Desynchronised();
            }

            string frame;
            if (_pending.Length == 0)
            {
                frame = chunk[start..newline];
            }
            else
            {
                _pending.Append(chunk, start, newline - start);
                frame = _pending.ToString();
                _pending.Clear();
            }

            // A frame is the text before the newline. Trailing '\r' is tolerated so a stream
            // that has been through a Windows text layer somewhere is still readable.
            frame = frame.TrimEnd('\r');
            if (frame.Length > 0)
            {
                frames.Add(frame);
            }

            start = newline + 1;
        }

        _pending.Append(chunk, start, chunk.Length - start);
        if (_pending.Length > MaxFrameBytes)
        {
            Desynchronised();
        }

        return frames;
    }

    private void Desynchronised()
    {
        _pending.Clear();
        throw new ServiceUnavailableException(
            "the service sent a frame larger than the protocol allows; the stream is out of step");
    }
}
