using System;

namespace Goosic.Windows.Presentation;

/// <summary>
/// The mini player's measurements and the steps its window takes when Lyrics or Up Next opens
/// beneath the card, the same numbers the macOS mini player uses (see docs/UI_DESIGN.md).
/// </summary>
public static class MiniPlayerLayout
{
    /// <summary>The card alone: cover and title, timeline and transport.</summary>
    public const double CollapsedHeight = 154;

    /// <summary>The shortest window that still shows a useful stretch of a pane below the card.</summary>
    public const double ExpandedMinimumHeight = 360;

    public const double DefaultExpandedHeight = 560;

    public const double Width = 320;

    /// <summary>How long the window takes to grow or shrink.</summary>
    public static readonly TimeSpan ResizeDuration = TimeSpan.FromMilliseconds(320);

    /// <summary>
    /// How long the controls stay out after the pointer leaves, so crossing the window's edge on
    /// the way to a menu does not make them flicker away and back.
    /// </summary>
    public static readonly TimeSpan HideDelay = TimeSpan.FromMilliseconds(350);

    /// <summary>The window's height in effective pixels, with or without a pane.</summary>
    /// <param name="remembered">The height an open pane last had, or zero for none yet.</param>
    public static double Height(bool expanded, double remembered) =>
        !expanded ? CollapsedHeight
        : remembered <= 0 ? DefaultExpandedHeight
        : Math.Max(remembered, ExpandedMinimumHeight);

    /// <summary>
    /// The height at <paramref name="progress"/> (0 to 1) of a resize from
    /// <paramref name="from"/> to <paramref name="to"/>, eased out so it settles rather than stops.
    /// </summary>
    public static double Step(double from, double to, double progress)
    {
        var t = Math.Clamp(progress, 0, 1);
        var eased = 1 - Math.Pow(1 - t, 3);
        return from + (to - from) * eased;
    }
}
