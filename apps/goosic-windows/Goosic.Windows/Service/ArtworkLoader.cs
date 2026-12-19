using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Goosic.Windows.Presentation;
using Microsoft.UI.Xaml.Media.Imaging;

namespace Goosic.Windows.Service;

/// <summary>
/// Fetches and caches catalog artwork.
/// </summary>
/// <remarks>
/// Fetching and caching are platform work -- each shell has its own HTTP stack and cache
/// directory. The two decisions that are not are mirrored from
/// <c>goosic_shell_support::artwork</c>: which hosts a catalog response may point the shell at,
/// and how a remote URL becomes a file name that cannot escape its directory.
///
/// Artwork is public CDN content, so this must stay anonymous: no cookies, no account headers,
/// exactly like a catalog read. The handler is constructed with cookies disabled rather than
/// merely not setting any, so nothing can acquire them later.
/// </remarks>
internal sealed class ArtworkLoader
{
    /// <summary>Artwork is small. Anything larger is not a thumbnail and is discarded.</summary>
    private static readonly long MaxBytes = PlaybackRules.ArtworkMaxBytes;

    /// <summary>So opening a dense screen cannot start hundreds of connections at once.</summary>
    private static readonly int MaxConcurrentFetches = ShellSupport.ArtworkMaxConcurrentFetches;

    private readonly HttpClient _http;
    private readonly SemaphoreSlim _slots = new(MaxConcurrentFetches, MaxConcurrentFetches);
    private readonly string _directory;
    private readonly ConcurrentDictionary<string, Task<string?>> _inFlight = new();
    private readonly HashSet<string> _onDisk = [];

    internal ArtworkLoader()
    {
        _directory = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "Goosic",
            "artwork");
        Directory.CreateDirectory(_directory);
        foreach (var file in Directory.EnumerateFiles(_directory, "*.img"))
        {
            _onDisk.Add(Path.GetFileName(file));
        }

        var handler = new HttpClientHandler
        {
            UseCookies = false,
            UseDefaultCredentials = false,
            AllowAutoRedirect = true,
        };
        _http = new HttpClient(handler) { Timeout = TimeSpan.FromSeconds(15) };
    }

    /// <summary>
    /// Whether this build is willing to fetch <paramref name="remote"/> at all: HTTPS from the hosts
    /// YouTube Music serves artwork from, matched on a label boundary. The rule is
    /// <c>goosic_shell_support::artwork::is_allowed</c>, which the Mac asks too.
    /// </summary>
    internal static bool IsAllowed(string remote) => PlaybackRules.ArtworkIsAllowed(remote);

    /// <summary>
    /// A stable, collision-resistant file name for a remote URL: 32 hex digits and nothing else,
    /// so a path built from it cannot climb out of the cache directory. The Rust rule names the
    /// same file on every platform.
    /// </summary>
    internal static string CacheKey(string remote) => PlaybackRules.ArtworkCacheKey(remote);

    /// <summary>
    /// The local file for <paramref name="remote"/>, fetching it if this is the first ask.
    /// </summary>
    /// <returns>The path, or <c>null</c> when the URL is refused or the fetch failed.</returns>
    internal Task<string?> LocalFileAsync(string? remote)
    {
        if (string.IsNullOrWhiteSpace(remote) || !IsAllowed(remote))
        {
            // A refused host leaves a blank card; saying so is how the next one is found.
            if (!string.IsNullOrWhiteSpace(remote))
            {
                BridgeLog.Write($"artwork refused: {BridgeLog.Describe(remote)}");
            }

            return Task.FromResult<string?>(null);
        }

        var name = CacheKey(remote) + ".img";
        var destination = Path.Combine(_directory, name);
        lock (_onDisk)
        {
            if (_onDisk.Contains(name))
            {
                return Task.FromResult<string?>(destination);
            }
        }

        // One fetch per URL however many cards ask for it: a shelf commonly repeats artwork, and
        // a dense screen would otherwise open the same connection several times over.
        return _inFlight.GetOrAdd(remote, key => FetchAsync(key, name, destination));
    }

    /// <summary>
    /// The picture for <paramref name="remote"/>, decoded, or <c>null</c> when there is none.
    /// </summary>
    /// <remarks>
    /// Every view that shows artwork comes here rather than decoding the file itself, because a
    /// picture that will not decode has to cost nothing more than a placeholder. Decoded
    /// separately, the exception ended the caller instead: a playlist whose cover failed lost
    /// the first song's cover it falls back to as well, and its header showed no picture at all.
    /// A cached file that does not decode is deleted, as the Linux shell does, so the next visit
    /// fetches it again instead of failing on the same bytes forever. Call it on the UI thread.
    /// </remarks>
    internal async Task<BitmapImage?> ImageAsync(string? remote)
    {
        var file = await LocalFileAsync(remote).ConfigureAwait(true);
        if (file is null)
        {
            return null;
        }

        try
        {
            var image = new BitmapImage();
            using var stream = File.OpenRead(file);
            await image.SetSourceAsync(stream.AsRandomAccessStream());
            return image;
        }
        catch (Exception error)
        {
            BridgeLog.Write($"artwork dropped, it did not decode ({error.GetType().Name}): {BridgeLog.Describe(remote!)}");
            Forget(file);
            return null;
        }
    }

    /// <summary>Deletes a cached file that turned out not to be a usable picture.</summary>
    private void Forget(string file)
    {
        lock (_onDisk)
        {
            _onDisk.Remove(Path.GetFileName(file));
        }

        try
        {
            File.Delete(file);
        }
        catch (Exception)
        {
            // Still in use or already gone; the next fetch overwrites it either way.
        }
    }

    private async Task<string?> FetchAsync(string remote, string name, string destination)
    {
        await _slots.WaitAsync().ConfigureAwait(false);
        try
        {
            using var response = await _http.GetAsync(remote).ConfigureAwait(false);
            if (!response.IsSuccessStatusCode)
            {
                return null;
            }

            var bytes = await response.Content.ReadAsByteArrayAsync().ConfigureAwait(false);
            if (bytes.Length == 0 || bytes.Length > MaxBytes || !ArtworkSignature.LooksLikeImage(bytes))
            {
                // Kept, a body that is not a picture, such as an error page served with a success
                // status, would be the card's "artwork" on every visit from then on.
                return null;
            }

            // Written beside the destination and moved onto it, so a half-written file can never
            // be picked up as a valid cache entry by a later read.
            var partial = destination + ".partial";
            await File.WriteAllBytesAsync(partial, bytes).ConfigureAwait(false);
            File.Move(partial, destination, overwrite: true);

            lock (_onDisk)
            {
                _onDisk.Add(name);
            }

            return destination;
        }
        catch (Exception)
        {
            // Artwork is decoration. A failure leaves the placeholder in place.
            return null;
        }
        finally
        {
            _slots.Release();
            _inFlight.TryRemove(remote, out _);
        }
    }
}
