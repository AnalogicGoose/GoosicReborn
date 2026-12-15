using System;
using System.Threading;
using System.Threading.Tasks;
using Goosic.Windows.Service;
using Microsoft.UI.Xaml;

namespace Goosic.Windows;

public sealed partial class MainWindow : Window
{
    // ---- Updates ------------------------------------------------------------------------------

    private AvailableUpdate? _update;
    private bool _updateBusy;

    /// <summary>Fills the Updates card and looks for a newer release once, shortly after launch.</summary>
    /// <remarks>
    /// The launch check waits so it never competes with the first page for the network, and only
    /// runs for a copy Setup installed: the portable ZIP and development builds cannot be updated
    /// in place, so telling them about a release would only offer a button that cannot work.
    /// </remarks>
    private void WireUpdates()
    {
        UpdateVersionText.Text = $"Goosic {AppUpdater.CurrentVersionText}";
        UpdateStatusText.Text = AppUpdater.CanInstall
            ? ""
            : "This copy was not installed by Setup, so it cannot update itself. Updates can still be checked for.";
        if (AppUpdater.CanInstall)
        {
            _ = CheckForUpdatesAsync(announce: true, delay: TimeSpan.FromSeconds(8));
        }

        UpdateReinstallRow.Visibility = UpdateReinstallSeparator.Visibility =
            AppUpdater.CanInstall ? Visibility.Visible : Visibility.Collapsed;
    }

    private async void OnCheckForUpdates(object sender, RoutedEventArgs e) =>
        await CheckForUpdatesAsync(announce: false, delay: TimeSpan.Zero);

    /// <summary>
    /// Installs the newest release again even when this copy believes it is current: the way out
    /// when an installation is damaged, or when the updater itself has the version wrong.
    /// </summary>
    private async void OnReinstall(object sender, RoutedEventArgs e)
    {
        if (_updateBusy || !AppUpdater.CanInstall)
        {
            return;
        }

        SetUpdateBusy(true);
        UpdateStatusText.Text = "Finding the latest release…";
        AvailableUpdate? latest;
        try
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            latest = await AppUpdater.CheckAsync(Model.UpdateChannel, reinstall: true, timeout.Token);
        }
        catch (Exception error)
        {
            BridgeLog.Write($"reinstall check failed: {error.GetType().Name}: {error.Message}");
            UpdateStatusText.Text = "Couldn’t reach GitHub to find the latest release. Try again later.";
            SetUpdateBusy(false);
            return;
        }

        SetUpdateBusy(false);
        if (latest is null)
        {
            UpdateStatusText.Text = "This copy is newer than the latest release on your update channel, so there is nothing to reinstall.";
            return;
        }

        await InstallAsync(latest);
    }

    private void SetUpdateBusy(bool busy)
    {
        _updateBusy = busy;
        UpdateInstallButton.IsEnabled = UpdateCheckButton.IsEnabled = UpdateReinstallButton.IsEnabled = !busy;
    }

    private async Task CheckForUpdatesAsync(bool announce, TimeSpan delay)
    {
        await Task.Delay(delay);
        if (_updateBusy)
        {
            return;
        }

        SetUpdateBusy(true);
        if (!announce)
        {
            UpdateStatusText.Text = "Checking for updates…";
        }

        try
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            _update = await AppUpdater.CheckAsync(Model.UpdateChannel, reinstall: false, timeout.Token);
            ShowUpdate();
            if (announce && _update is { } found)
            {
                Model.ReportStatus($"Goosic {found.Title} is available. Install it from Settings.");
            }
        }
        catch (Exception error)
        {
            BridgeLog.Write($"update check failed: {error.GetType().Name}: {error.Message}");
            // A silent launch check that fails says nothing; the listener did not ask.
            if (!announce)
            {
                UpdateStatusText.Text = "Couldn’t reach GitHub to check for updates. Try again later.";
            }
        }
        finally
        {
            SetUpdateBusy(false);
        }
    }

    private void ShowUpdate()
    {
        if (_update is not { } update)
        {
            UpdateStatusText.Text = AppUpdater.CurrentVersion is null
                ? "This is a development build; releases are compared with packaged versions only."
                : "Goosic is up to date.";
            UpdateInstallButton.Visibility = Visibility.Collapsed;
            return;
        }

        var version = update.Title;
        UpdateStatusText.Text = AppUpdater.CanInstall
            ? $"Goosic {version} is available. Installing closes Goosic and reopens it when Setup finishes."
            : $"Goosic {version} is available on GitHub.";
        UpdateInstallButton.Content = $"Install {version}";
        UpdateInstallButton.Visibility = AppUpdater.CanInstall ? Visibility.Visible : Visibility.Collapsed;
    }

    private async void OnInstallUpdate(object sender, RoutedEventArgs e)
    {
        if (_update is { } update && !_updateBusy && AppUpdater.CanInstall)
        {
            await InstallAsync(update);
        }
    }

    private async Task InstallAsync(AvailableUpdate update)
    {
        SetUpdateBusy(true);
        UpdateProgress.Value = 0;
        UpdateProgress.Visibility = Visibility.Visible;
        UpdateStatusText.Text = $"Downloading Goosic {update.Title}…";
        try
        {
            var progress = new Progress<double>(fraction => UpdateProgress.Value = fraction);
            var setup = await AppUpdater.DownloadAsync(update, progress, CancellationToken.None);
            UpdateStatusText.Text = "Starting Setup…";
            AppUpdater.StartSetup(setup);
            // Setup replaces these files, so Goosic has to be gone before it copies them.
            Application.Current.Exit();
        }
        catch (Exception error)
        {
            BridgeLog.Write($"update install failed: {error.GetType().Name}: {error.Message}");
            UpdateStatusText.Text = error is System.IO.InvalidDataException
                ? error.Message
                : "The update couldn’t be downloaded. Check your connection and try again.";
            UpdateProgress.Visibility = Visibility.Collapsed;
            SetUpdateBusy(false);
        }
    }
}
