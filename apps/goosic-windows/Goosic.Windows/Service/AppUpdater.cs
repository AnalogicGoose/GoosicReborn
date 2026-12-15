using System;
using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;
using Goosic.Windows.Presentation;

namespace Goosic.Windows.Service;

/// <summary>A release newer than this build, and the verified way to install it.</summary>
internal sealed record AvailableUpdate(string Title, string SetupName, string SetupUrl, string Sha256);

/// <summary>
/// Finds, downloads, verifies, and starts the Setup of a newer Goosic from GitHub releases.
/// </summary>
/// <remarks>
/// <para>
/// This belongs to the Windows shell, not to the service: an update replaces the shell's own
/// files through the Setup program this platform ships, and nothing about it is a catalog read or
/// a playback decision. It sends no cookie, account header, or credential; the only requests are
/// anonymous reads of the public update feed, the release listing behind it, and its files.
/// </para>
/// <para>
/// Setup is run only if its SHA-256 matches the one GitHub recorded for the release, and only when
/// it was downloaded from this repository's releases. That checks the file arrived intact; the
/// installer is unsigned, so it cannot vouch for who published the release.
/// </para>
/// </remarks>
internal static class AppUpdater
{
    /// <summary>
    /// The update feed: every release by build number. <c>.github/workflows/update-feed.yml</c>
    /// writes it when a release is published.
    /// </summary>
    private const string Feed = "https://raw.githubusercontent.com/AnalogicGoose/GoosicReborn/updates/releases.json";

    /// <summary>GitHub's own release list, which the feed is written from, for when the feed cannot be read.</summary>
    private const string Releases = "https://api.github.com/repos/AnalogicGoose/GoosicReborn/releases?per_page=30";

    private static readonly HttpClient Http = CreateClient();

    /// <summary>
    /// This build's version, from the value Setup packaging stamps into it; null for a
    /// development build, which the project marks as 0.0.0.
    /// </summary>
    internal static Version? CurrentVersion { get; } = UpdateRules.ParseVersion(
        Assembly.GetEntryAssembly()?.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion)
        is { } stamped && stamped > new Version(0, 0, 0, UpdateRules.ReleaseRank) ? stamped : null;

    internal static string CurrentVersionText =>
        CurrentVersion is { } version ? UpdateRules.Format(version) : "development build";

    /// <summary>
    /// Whether this copy was installed by Setup, which is the only kind Setup can update. The
    /// portable ZIP and development builds have no uninstaller beside them.
    /// </summary>
    internal static bool CanInstall =>
        CurrentVersion is not null && File.Exists(Path.Combine(AppContext.BaseDirectory, "unins000.exe"));

    /// <summary>
    /// The release <paramref name="channel"/> offers if it is newer than this build, else null.
    /// With <paramref name="reinstall"/>, the newest release even when this build already reports
    /// it, which repairs a copy that is damaged or wrong about its own version.
    /// </summary>
    /// <remarks>
    /// What is offered is <c>goosic_shell_support::update_feed</c>'s decision, the Linux app's rule
    /// too. When the published feed cannot be used, the same rule writes one from GitHub's release
    /// list, so a feed that is missing never reads as being up to date.
    /// </remarks>
    internal static async Task<AvailableUpdate?> CheckAsync(string channel, bool reinstall, CancellationToken cancel)
    {
        JsonObject? answer = null;
        try
        {
            using var patience = CancellationTokenSource.CreateLinkedTokenSource(cancel);
            patience.CancelAfter(TimeSpan.FromSeconds(8));
            answer = Choose(await Http.GetStringAsync(Feed, patience.Token).ConfigureAwait(false), channel, reinstall);
        }
        catch (Exception error) when (error is HttpRequestException or OperationCanceledException
            && !cancel.IsCancellationRequested)
        {
            BridgeLog.Write($"update feed unavailable: {error.GetType().Name}: {error.Message}");
        }

        if (answer is null)
        {
            var list = await Http.GetStringAsync(Releases, cancel).ConfigureAwait(false);
            var written = SharedQueue.Rule("buildUpdateFeed", new JsonObject { ["releases"] = list })?.GetValue<string>();
            answer = written is null ? null : Choose(written, channel, reinstall);
        }

        if (answer is null)
        {
            throw new HttpRequestException("Neither the update feed nor the release list could be read.");
        }

        if (answer["offer"] is not JsonObject offer)
        {
            return null;
        }

        var update = new AvailableUpdate(
            offer["title"]!.GetValue<string>(),
            offer["name"]!.GetValue<string>(),
            offer["url"]!.GetValue<string>(),
            offer["sha256"]!.GetValue<string>());
        if (!UpdateRules.IsTrustedDownload(update.SetupUrl) || !UpdateRules.IsSetupName(update.SetupName))
        {
            BridgeLog.Write($"update {update.Title} has no verifiable Setup for this machine");
            return null;
        }

        return update;
    }

    /// <summary>What a feed offers this copy, as <c>{"offer": …}</c>, or null when the feed is unusable.</summary>
    private static JsonObject? Choose(string feed, string channel, bool reinstall) =>
        SharedQueue.Rule("chooseUpdate", new JsonObject
        {
            ["feed"] = feed,
            ["current"] = CurrentVersion is { } current ? UpdateRules.Spelled(current) : null,
            ["platform"] = RuntimeInformation.ProcessArchitecture == Architecture.X64 ? "windows-x64" : "windows-other",
            ["channel"] = channel,
            ["reinstall"] = reinstall,
        }) as JsonObject;

    /// <summary>Downloads Setup and returns its path once its checksum matches the release's.</summary>
    internal static async Task<string> DownloadAsync(AvailableUpdate update, IProgress<double> progress,
        CancellationToken cancel)
    {
        var folder = Path.Combine(Path.GetTempPath(), "Goosic-update");
        Directory.CreateDirectory(folder);
        // Setup cannot delete itself while it runs, so each update clears what earlier ones left.
        foreach (var earlier in Directory.EnumerateFiles(folder, "*-setup.exe"))
        {
            try
            {
                File.Delete(earlier);
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                BridgeLog.Write($"earlier Setup kept: {error.GetType().Name}");
            }
        }

        var path = Path.Combine(folder, update.SetupName);
        using (var response = await Http.GetAsync(update.SetupUrl, HttpCompletionOption.ResponseHeadersRead, cancel)
            .ConfigureAwait(false))
        {
            response.EnsureSuccessStatusCode();
            var total = response.Content.Headers.ContentLength;
            await using var source = await response.Content.ReadAsStreamAsync(cancel).ConfigureAwait(false);
            await using var target = File.Create(path);
            var buffer = new byte[81920];
            long received = 0;
            int read;
            while ((read = await source.ReadAsync(buffer, cancel).ConfigureAwait(false)) > 0)
            {
                await target.WriteAsync(buffer.AsMemory(0, read), cancel).ConfigureAwait(false);
                received += read;
                if (total > 0)
                {
                    progress.Report((double)received / total.Value);
                }
            }
        }

        string actual;
        await using (var file = File.OpenRead(path))
        {
            actual = Convert.ToHexStringLower(await SHA256.HashDataAsync(file, cancel).ConfigureAwait(false));
        }

        if (actual != update.Sha256)
        {
            File.Delete(path);
            throw new InvalidDataException("The downloaded Setup did not match the release's checksum, so it was deleted.");
        }

        return path;
    }

    /// <summary>
    /// Starts Setup to replace this installation, and reopens Goosic when it finishes.
    /// </summary>
    /// <remarks>
    /// The caller exits straight afterwards so Setup can replace the running files; Setup's
    /// <c>/CLOSEAPPLICATIONS</c> closes anything still holding them. <c>/RELAUNCH=1</c> is read by
    /// Setup itself, which starts the new version once it has installed it.
    /// </remarks>
    internal static void StartSetup(string setupPath)
    {
        Process.Start(new ProcessStartInfo(setupPath)
        {
            Arguments = "/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /RELAUNCH=1",
            UseShellExecute = true,
        });
    }

    private static HttpClient CreateClient()
    {
        var client = new HttpClient { Timeout = TimeSpan.FromMinutes(10) };
        // GitHub's API refuses requests without a User-Agent.
        client.DefaultRequestHeaders.UserAgent.ParseAdd($"Goosic/{CurrentVersionText.Replace(' ', '-')}");
        client.DefaultRequestHeaders.Accept.ParseAdd("application/vnd.github+json");
        return client;
    }
}
