using System;
using Goosic.Windows.Service;
using Microsoft.UI.Xaml;
using Microsoft.Windows.System.Power;

namespace Goosic.Windows;

public sealed partial class MainWindow : Window
{
    // ---- System suspend ---------------------------------------------------------------------

    /// <summary>
    /// Pauses when the computer goes to sleep, so waking it is silent until the listener presses
    /// play, as on the Mac. The renderer would otherwise carry on from where it stopped the moment
    /// the machine wakes. The pause is the listener's own, through the same path as the sleep
    /// timer, so a late playing sample cannot undo it.
    /// </summary>
    private void WireSystemSuspend()
    {
        try
        {
            PowerManager.SystemSuspendStatusChanged += OnSystemSuspendStatusChanged;
        }
        catch (Exception error)
        {
            // Playback still works without it; the machine just resumes where it left off.
            BridgeLog.Write($"suspend notification error {error.GetType().Name}: {error.Message}");
            return;
        }

        Closed += (_, _) => PowerManager.SystemSuspendStatusChanged -= OnSystemSuspendStatusChanged;
    }

    private void OnSystemSuspendStatusChanged(object? sender, object args)
    {
        if (PowerManager.SystemSuspendStatus != SystemSuspendStatus.Entering)
        {
            return;
        }

        // Raised off the UI thread, with only a moment before the machine sleeps.
        DispatcherQueue.TryEnqueue(async () =>
        {
            var wasPlaying = Model.IsPlaying;
            await PauseForSleepAsync();
            BridgeLog.Write($"system suspend: paused={wasPlaying}");
        });
    }
}
