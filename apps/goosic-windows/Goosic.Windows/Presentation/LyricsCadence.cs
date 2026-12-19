using System;

namespace Goosic.Windows.Presentation;

/// <summary>
/// Which display frames redraw the line being sung: every frame up to about a hundred a second,
/// and every second or third frame on faster screens, always the same number apart.
/// </summary>
/// <remarks>
/// Each redraw changes the colour of the line's letters, and every one of those changes has
/// XAML render the line again and the compositor draw the window again, the cover backdrop, the
/// blurred lyric lines and the glass included. On a 120, 144 or 240 Hz screen that was work done
/// two or three times for a difference no one can see. A timed sixtieth was tried before and drew
/// on an uneven two-or-three-frame cadence on a 144 Hz screen, which showed as the sweep
/// stuttering, so this counts frames instead of timing them: the stride is a whole number of
/// frames, fixed for the screen, so the sweep keeps an even beat on any refresh rate. A 60, 75, 90
/// or 100 Hz screen still draws on every frame.
/// </remarks>
public sealed class LyricsCadence
{
    /// <summary>The most redraws a second: just above 100, so a 100 Hz screen keeps every frame.</summary>
    public const double MaxRate = 104;

    /// <summary>
    /// Frames drawn while the screen's frame interval is measured. Their average is steady where a
    /// single frame's interval, with its timing jitter, could pick the wrong stride.
    /// </summary>
    public const int Warmup = 8;

    private TimeSpan? _last;
    private TimeSpan _first;
    private int _measured;
    private double _period;
    private int _frames;

    /// <summary>The screen's frame interval in seconds, once measured; zero before.</summary>
    public double Period => _period;

    /// <summary>Whether the display frame at <paramref name="frame"/> redraws the line.</summary>
    /// <param name="frame">The frame's own time, from <c>RenderingEventArgs.RenderingTime</c>.</param>
    public bool Next(TimeSpan frame)
    {
        if (_last is not { } last)
        {
            _last = _first = frame;
            return true;
        }

        var interval = (frame - last).TotalSeconds;
        if (interval <= 0)
        {
            // The same frame reported again: it was already drawn or already skipped.
            return false;
        }

        _last = frame;
        if (_measured < Warmup)
        {
            _measured++;
            if (_measured == Warmup)
            {
                _period = (frame - _first).TotalSeconds / Warmup;
            }

            return true;
        }

        // Follow slow drift, but not a frame the system dropped, which is counted below instead.
        if (interval < _period * 1.5)
        {
            _period += (interval - _period) * 0.05;
        }

        _frames += Math.Max(1, (int)Math.Round(interval / _period));
        if (_frames < Stride)
        {
            return false;
        }

        _frames = 0;
        return true;
    }

    /// <summary>How many frames apart the line redraws on this screen.</summary>
    public int Stride => _period <= 0 ? 1 : Math.Max(1, (int)Math.Ceiling(1 / (MaxRate * _period)));

    /// <summary>Starts over, for when the drawing stops and later starts again.</summary>
    public void Reset()
    {
        _last = null;
        _measured = 0;
        _period = 0;
        _frames = 0;
    }
}
