using System;
using System.Threading.Tasks;
using Goosic.Windows.Presentation;
using Goosic.Windows.Service;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Goosic.Windows;

public sealed partial class MainWindow : Window
{
    // ---- Sleep timer ------------------------------------------------------------------------

    private DispatcherTimer? _sleepTimer;
    private DateTimeOffset _sleepAt;

    /// <summary>
    /// Stop after a while, or when this song ends, as Apple Music and Spotify offer. It pauses
    /// rather than quitting, so the queue is where it was in the morning.
    /// </summary>
    private MenuFlyoutSubItem BuildSleepTimerMenu()
    {
        var menu = new MenuFlyoutSubItem
        {
            Text = SleepTimerLabel(),
            Icon = new FontIcon { Glyph = "" },
        };
        foreach (var minutes in new[] { 15, 30, 45, 60 })
        {
            var item = new MenuFlyoutItem { Text = $"{minutes} minutes" };
            item.Click += (_, _) => StartSleepTimer(TimeSpan.FromMinutes(minutes));
            menu.Items.Add(item);
        }

        var end = new MenuFlyoutItem { Text = "End of this song" };
        end.Click += (_, _) =>
        {
            CancelSleepTimer();
            // The engine stops at the end exactly where that end would otherwise advance.
            Model.SetSleepAtEndOfSong(true);
            Model.ReportStatus("Goosic will stop when this song ends.");
        };
        menu.Items.Add(end);

        if (_sleepTimer is not null || Model.SleepsAtEndOfSong)
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            var off = new MenuFlyoutItem { Text = "Turn off sleep timer" };
            off.Click += (_, _) =>
            {
                CancelSleepTimer();
                Model.ReportStatus("Sleep timer off.");
            };
            menu.Items.Add(off);
        }

        return menu;
    }

    private string SleepTimerLabel() =>
        SharedQueue.SleepTimerLabel(_sleepTimer is null ? null : _sleepAt - DateTimeOffset.Now, Model.SleepsAtEndOfSong);

    private void StartSleepTimer(TimeSpan after)
    {
        CancelSleepTimer();
        _sleepAt = DateTimeOffset.Now + after;
        _sleepTimer = new DispatcherTimer { Interval = after };
        _sleepTimer.Tick += async (_, _) =>
        {
            CancelSleepTimer();
            await PauseForSleepAsync();
        };
        _sleepTimer.Start();
        Model.ReportStatus($"Goosic will stop in {(int)after.TotalMinutes} minutes.");
    }

    private void CancelSleepTimer()
    {
        _sleepTimer?.Stop();
        _sleepTimer = null;
        if (Model.SleepsAtEndOfSong)
        {
            Model.SetSleepAtEndOfSong(false);
        }
    }

    private async Task PauseForSleepAsync()
    {
        if (Model.IsPlaying)
        {
            await TogglePauseAsync();
        }
    }
}
