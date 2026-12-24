using System;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Threading.Tasks;
using Microsoft.UI.Xaml.Controls;
using Microsoft.Web.WebView2.Core;

namespace Goosic.Windows.Service;

/// <summary>What the page reported, once it has been believed.</summary>
internal sealed record BridgeEvent
{
    [JsonPropertyName("videoId")] public string VideoId { get; init; } = "";
    [JsonPropertyName("sequence")] public ulong Sequence { get; init; }
    [JsonPropertyName("state")] public string State { get; init; } = "";
    [JsonPropertyName("currentTime")] public double CurrentTime { get; init; }
    [JsonPropertyName("duration")] public double Duration { get; init; }
    [JsonPropertyName("isAdvertisement")] public bool IsAdvertisement { get; init; }
    [JsonPropertyName("volume")] public double Volume { get; init; }
    [JsonPropertyName("muted")] public bool Muted { get; init; }

    /// <summary>Playing but unable to advance: seeking or short of data. Absent from an older observer.</summary>
    [JsonPropertyName("buffering")] public bool? Buffering { get; init; }

    /// <summary><c>Date.now()</c> in the page when <see cref="CurrentTime"/> was read, in epoch milliseconds.</summary>
    [JsonPropertyName("sampledAt")] public double? SampledAt { get; init; }
}

/// <summary>The verdict the rules library returned for one message.</summary>
internal sealed record BridgeVerdict
{
    [JsonPropertyName("accepted")] public bool Accepted { get; init; }
    [JsonPropertyName("reason")] public string? Reason { get; init; }
    [JsonPropertyName("event")] public BridgeEvent? Event { get; init; }
}

/// <summary>
/// Plays a track in the official web player, inside a WebView2.
/// </summary>
/// <remarks>
/// This is the Windows counterpart to the macOS WKWebView host, and it carries the same
/// responsibility: the page is a renderer, never an authority. Rust owns the lease, so the host
/// claims one before anything loads and reports what the page confirms rather than what the
/// shell asked for.
///
/// Nothing the page says is trusted on its own. Every message is handed to
/// <c>goosic-shell-support</c>, which decides whether it came from the current document, the
/// active lease generation, the requested track, and a sequence that advanced -- and the answer
/// is applied here without second-guessing it. Advertisements are reported as markers and never
/// bypassed.
/// </remarks>
internal sealed class OfficialPlaybackHost
{
    private readonly Microsoft.UI.Xaml.Controls.Panel _container;
    private WebView2 _view = new();
    private string _profileName = WebProfiles.GuestProfile;
    private readonly GoosicServiceClient _client;
    private string _token = "";
    private string _videoId = "";
    private ulong _generation;
    private ulong _lastSequence;
    private bool _ready;
    private bool _observerPending;

    /// <summary>The navigation that carries the requested track; only its document gets the observer.</summary>
    private ulong _observerNavigation;

    /// <summary>The id the listener asked for, which stays the same when the page swaps in another version.</summary>
    private string _requestedVideoId = "";

    /// <summary>How many versions have been loaded in place of the listener's choice.</summary>
    private int _adoptions;

    /// <summary>A load has been asked for and has not been heard playing, failed or given up on yet.</summary>
    private bool _awaitingStartValue;

    /// <summary>
    /// Whether a requested track is still being watched for its start. Every change also decides
    /// the loading indicator, which therefore can never outlive the start watch.
    /// </summary>
    private bool AwaitingStart
    {
        get => _awaitingStartValue;
        set
        {
            _awaitingStartValue = value;
            RefreshLoading();
        }
    }

    /// <summary>Whether the listener's latest press, or the load itself, asked for a pause.</summary>
    private bool _requestedPaused;

    /// <summary>Whether the latest accepted sample said the media is buffering.</summary>
    private bool _lastBuffering;

    private bool _loadingShown;

    /// <summary>Watches the playing song for a stall and recovers it; see <see cref="Presentation.StallWatch"/>.</summary>
    private readonly Presentation.StallWatch _stallWatch = new();

    /// <summary>Where to seek once the reload the stall watch asked for plays.</summary>
    private double? _resumeAfterStall;

    /// <summary>
    /// The page stopped delivering the song and the listener has been told. It is not shown as
    /// loading from then on, which is what spun forever (#267).
    /// </summary>
    private bool _playbackStopped;

    /// <summary>Raised with the sentence when the page stops delivering the song, and with null once it is back.</summary>
    internal event Action<string?>? PlaybackStopped;

    /// <summary>Raised when the player should start or stop showing that it is loading.</summary>
    internal event Action<bool>? LoadingChanged;

    /// <summary>
    /// Asks <c>shows_loading</c>, which the Mac asks too, and reports only a change.
    /// </summary>
    private void RefreshLoading()
    {
        var shows = Presentation.PlaybackRules.ShowsLoading(
            _awaitingStartValue, _lastBuffering && !_playbackStopped, _requestedPaused);
        if (shows == _loadingShown)
        {
            return;
        }

        _loadingShown = shows;
        LoadingChanged?.Invoke(shows);
    }
    private bool _heardPlaying;
    private bool _listenerTookOver;

    /// <summary>The page's switch before the requested track played is being resolved.</summary>
    private bool _resolvingSwitch;

    /// <summary>The listener pressed Pause while that switch was being resolved.</summary>
    private bool _pauseAfterSwitch;

    /// <summary>
    /// This load replaces a swapped song the listener paused, so its first playing report is paused
    /// rather than let run.
    /// </summary>
    private bool _startPaused;

    /// <summary>
    /// A swapped song the listener paused was refused, so the track the queue moves on to starts
    /// paused rather than playing over that pause. It is not timed, because the move on can wait
    /// on radio recommendations for as long as they take to load. The next play of any kind
    /// clears it, and a Play or Pause press does too; a song the listener chooses is a fresh
    /// choice to play and is never paused by it.
    /// </summary>
    private bool _pauseNextAdvance;
    private long _startWatch;
    private long _playRequest;

    /// <summary>The request the current load belongs to, and when it began.</summary>
    private long _loadRequest;
    private DateTime _loadBegan = DateTime.MinValue;
    private readonly System.Threading.SemaphoreSlim _playGate = new(1, 1);

    internal OfficialPlaybackHost(Microsoft.UI.Xaml.Controls.Panel container, GoosicServiceClient client)
    {
        _container = container;
        _client = client;
    }

    /// <summary>
    /// Opens the player into an account's profile, or the guest one, from the next track on.
    /// </summary>
    /// <remarks>
    /// A WebView2 cannot move between profiles, so the renderer is torn down and a new one is made
    /// on the next load. The caller has already given the lease back: tearing down is what silences
    /// the old renderer, and a player that kept sounding across an account change would be playing
    /// under an owner Rust no longer recognises.
    /// </remarks>
    internal void BindProfile(string? webProfileId)
    {
        var name = WebProfiles.NameFor(webProfileId);
        if (name == _profileName)
        {
            return;
        }

        _profileName = name;
        Stop();
    }

    /// <summary>Silences and discards the renderer, and refuses anything it still reports.</summary>
    internal void Stop()
    {
        _token = "";
        _videoId = "";
        _requestedVideoId = "";
        _observerPending = false;
        AwaitingStart = false;
        _startWatch++;
        // The primer was registered with the renderer being discarded; its id means nothing to the next.
        _volumePrimerId = null;
        if (_ready)
        {
            _view.CoreWebView2.WebMessageReceived -= OnWebMessage;
            _container.Children.Remove(_view);
            _view.Close();
            _view = new WebView2();
            _ready = false;
        }
    }

    /// <summary>Raised when the page reports something the rules accepted.</summary>
    internal event Action<BridgeEvent>? Sampled;

    /// <summary>
    /// Raised with the requested video id when the page moved on to a track of its own choosing.
    /// </summary>
    internal event Action<string>? PageMovedOn;

    /// <summary>Raised with the requested id when the page replaced it without playing it.</summary>
    internal event Action<string>? PageRefused;

    /// <summary>
    /// Asked, before the requested track was ever heard, whether the page's replacement is the same
    /// song under another id. Given the requested id, the page's id and the page's title.
    /// </summary>
    internal Func<string, string, string, bool>? IsSubstitute;

    private string _lastState = "";
    private DateTime _lastSampleLogged = DateTime.MinValue;
    private bool _lastLoggedAd;

    /// <summary>
    /// Says so when YouTube Music paused the track to ask whether anyone is still listening.
    /// </summary>
    /// <remarks>
    /// The prompt is the page's, and it is answered only by the listener pressing Play; this only
    /// explains a pause nobody asked for.
    /// </remarks>
    private async Task NoticeIdlePromptAsync()
    {
        try
        {
            var shown = await _view.CoreWebView2.ExecuteScriptAsync(ShellSupport.IdlePromptScript);
            if (shown == "true")
            {
                BridgeLog.Write("the page paused to ask whether anyone is still listening");
                Status?.Invoke("YouTube Music paused to check you’re still listening. Press Play to continue.");
            }
        }
        catch (Exception error)
        {
            BridgeLog.Write($"idle prompt check failed: {error.GetType().Name}");
        }
    }

    /// <summary>Whether the requested track has been heard playing under this load.</summary>
    private bool _heardRequested;

    private int _strayReports;
    private string? _lastRejection;

    /// <summary>The volume and mute the listener last chose, or null before they chose one.</summary>
    private double? _preferredVolume;
    private bool _preferredMuted;
    private string? _volumePrimerId;
    private DateTime _lastVolumeFix = DateTime.MinValue;
    private bool _movedOnHandled;

    /// <summary>Raised with a notice about how playback works inside; shown only in debug mode.</summary>
    internal event Action<string>? Status;

    /// <summary>
    /// Raised when a track the listener asked for cannot start, with words meant for them.
    /// </summary>
    /// <remarks>
    /// <see cref="Status"/> is a diagnostic and stays hidden outside debug mode, so a failure
    /// reported only there looked like a click that did nothing.
    /// </remarks>
    internal event Action<string>? Failed;

    /// <summary>Whether this host currently owns a loaded official document.</summary>
    internal bool HasLoadedTrack => _ready && _videoId.Length > 0;

    /// <summary>
    /// Claims the lease and loads a track.
    /// </summary>
    /// <remarks>
    /// The claim comes first. A renderer that started producing sound before Rust agreed would
    /// have escaped the authority, which is the one thing every shell has to get right.
    /// </remarks>
    /// <param name="natural">
    /// The queue moved on by itself. Only such a load inherits a pause carried from a refused swap;
    /// a song the listener chooses is a fresh choice to play.
    /// </param>
    internal async Task PlayAsync(string videoId, bool natural = false)
    {
        if (!ShellSupport.IsValidVideoId(videoId))
        {
            BridgeLog.Write("play refused: not a video id");
            Failed?.Invoke("That song can\u2019t be played.");
            return;
        }

        BridgeLog.Write($"play requested {videoId}");

        // Clicking a row again while it loads used to abort the load and start it over, so an
        // impatient second click made a slow start slower and a stuck one look like a failure.
        // Only while that load is still the latest request, and only for as long as a load can
        // reasonably take: a different track chosen since, or a load that hung, is not waited on.
        if (AwaitingStart && videoId == _requestedVideoId && _playRequest == _loadRequest
            && DateTime.UtcNow - _loadBegan < TimeSpan.FromSeconds(30))
        {
            BridgeLog.Write("play ignored: that track is already loading");
            return;
        }

        var startPaused = natural && _pauseNextAdvance;
        _pauseNextAdvance = false;
        _adoptions = 0;
        await StartAsync(videoId, videoId, startPaused).ConfigureAwait(true);
    }

    /// <param name="loadId">The id the page is sent to.</param>
    /// <param name="requestedId">The id the listener chose, which differs when the page plays it under another.</param>
    /// <param name="startPaused">Keep the new load paused: the listener paused while it was being decided.</param>
    /// <param name="stallReload">This is the reload the stall watch asked for, which keeps the song's recovery.</param>
    private async Task StartAsync(string loadId, string requestedId, bool startPaused = false, bool stallReload = false)
    {
        // Loads are serialised, and only the most recent request survives the wait. Two that ran
        // together would each read the lease, each release it, and each claim it -- leaving one
        // renderer holding a generation the other just released.
        var request = System.Threading.Interlocked.Increment(ref _playRequest);
        await _playGate.WaitAsync().ConfigureAwait(true);
        try
        {
            if (request != _playRequest)
            {
                BridgeLog.Write("play superseded by a newer request");
                return;
            }

            _loadRequest = request;
            _loadBegan = DateTime.UtcNow;
            await LoadAsync(loadId, requestedId, startPaused, stallReload).ConfigureAwait(true);
        }
        catch (Exception error)
        {
            // Reached from a click handler, where an exception that escapes ends the process. The
            // lease may have been claimed for a renderer that never loaded; nothing reports under
            // it, and the next request releases it as it would any other.
            BridgeLog.Write($"play failed: {error.GetType().Name}: {error.Message}");
            _token = "";
            _videoId = "";
            _observerPending = false;
            AwaitingStart = false;
            _startWatch++;
            Failed?.Invoke("The player couldn\u2019t start. Try the song again.");
        }
        finally
        {
            _playGate.Release();
        }
    }

    private async Task LoadAsync(string videoId, string requestedId, bool startPaused, bool stallReload = false)
    {
        // The page being replaced keeps posting until it unloads. Its reports are refused from
        // this moment rather than after the new claim: between Rust releasing the old lease and
        // granting the new one there is no owner at all, and a report forwarded in that window is
        // rejected with "no playback owner is active".
        _token = "";
        _videoId = "";
        // Nor may the page being replaced be given the next track's observer: its load can still
        // complete while the lease is being claimed, and an observer for this request inside that
        // document reports the old song as a stray one, which skipped the track just chosen.
        _observerPending = false;
        _requestedVideoId = requestedId;
        _requestedPaused = startPaused;
        _lastBuffering = false;
        _stallWatch.BeginLoad(newSong: !stallReload);
        if (!stallReload)
        {
            _resumeAfterStall = null;
        }

        SetPlaybackStopped(null);
        _heardPlaying = false;
        AwaitingStart = true;
        // A pause carried over from a swapped song is the listener's, so the start watch must not
        // nudge the new load into playing.
        _listenerTookOver = startPaused;
        _startPaused = startPaused;
        _startWatch++;

        try
        {
            // The authority is asked what it currently holds rather than told. `claim` takes the
            // generation the caller believes is active and refuses anything else, which is how a
            // shell working from a stale idea of the lease is caught instead of quietly winning.
            var snapshot = await _client.RequestAsync("state.get").ConfigureAwait(true);
            var owner = snapshot?["state"]?["owner"]?.GetValue<string>() ?? "none";
            var generation = snapshot?["state"]?["generation"]?.GetValue<ulong>() ?? 0;
            BridgeLog.Write($"authority holds owner={owner} generation={generation}");

            // One owner at a time: switching tracks means giving the lease back before taking it
            // again, and the release is what quiesces the renderer that currently holds it.
            if (owner != "none")
            {
                var released = await _client.RequestAsync("playback.release", new System.Text.Json.Nodes.JsonObject
                {
                    ["owner"] = owner,
                    ["generation"] = generation,
                }).ConfigureAwait(true);
                generation = released?["state"]?["generation"]?.GetValue<ulong>() ?? generation + 1;
            }

            var claim = await _client.RequestAsync("playback.claim", new System.Text.Json.Nodes.JsonObject
            {
                ["owner"] = "officialWebView",
                ["generation"] = generation,
            }).ConfigureAwait(true);

            // The generation the observer is stamped with is the one Rust just issued, so an
            // event from the previous lease cannot be mistaken for this one.
            _generation = claim?["state"]?["generation"]?.GetValue<ulong>() ?? generation + 1;
        }
        catch (ServiceRefusedException refused)
        {
            BridgeLog.Write($"claim refused: {refused.Code} {refused.Message}");
            // Rust refused the transition. That is an answer, not a failure to be worked around.
            AwaitingStart = false;
            Status?.Invoke($"Rust refused the claim: {refused.Message}");
            Failed?.Invoke("That song couldn\u2019t be started. Try it again.");
            return;
        }
        catch (ServiceUnavailableException unavailable)
        {
            AwaitingStart = false;
            Status?.Invoke(unavailable.Message);
            Failed?.Invoke("Goosic stopped responding. Reopen the app and try again.");
            return;
        }

        // A fresh token per load, so a message from the document being replaced is recognisable
        // as coming from a superseded page rather than being mistaken for the new one.
        _token = Guid.NewGuid().ToString("n");
        _videoId = videoId;
        _lastSequence = 0;
        _strayReports = 0;
        _movedOnHandled = false;
        _heardRequested = false;
        _lastState = "";

        BridgeLog.Write($"lease claimed generation={_generation}; preparing WebView2");
        await EnsureReadyAsync().ConfigureAwait(true);
        BridgeLog.Write("WebView2 ready");

        var token = _token;
        await PrimeVolumeAsync(_view.CoreWebView2);
        // The renderer was discarded, or the account changed, while this load was being prepared.
        if (token != _token || !_ready)
        {
            BridgeLog.Write("load abandoned: the renderer was replaced while it was prepared");
            AwaitingStart = false;
            return;
        }

        // The observer for this load is installed once the page has finished loading; see
        // InstallObserverAsync for why it is not a document-created script. It is promised only
        // here, with nothing awaited before the navigation, so the only document that can claim
        // it is the one this navigation produces.
        _observerPending = true;
        _observerNavigation = 0;
        BridgeLog.Write($"claimed generation={_generation}; loading requested track");
        _view.CoreWebView2.Navigate($"https://{ShellSupport.AllowedHost}/watch?v={Uri.EscapeDataString(videoId)}");
    }

    private async Task EnsureReadyAsync()
    {
        if (_ready)
        {
            return;
        }

        BridgeLog.Write($"initialising WebView2 (control loaded={_view.IsLoaded})");

        // Every surface shares one environment, and the player opens into the active account's
        // profile -- or the guest one -- so it plays with that account's cookies and no other.
        CoreWebView2Environment environment;
        try
        {
            environment = await WebProfiles.EnvironmentAsync();
        }
        catch (Exception error)
        {
            BridgeLog.Write($"WebView2 environment failed: {error.Message}");
            Status?.Invoke($"The web player could not start: {error.Message}");
            throw;
        }

        _view.Width = 1;
        _view.Height = 1;
        _view.IsHitTestVisible = false;
        if (!_container.Children.Contains(_view))
        {
            _container.Children.Add(_view);
        }

        BridgeLog.Write($"WebView2 environment created, runtime {environment.BrowserVersionString}");

        // Bounded, because the failure this guards against is a wait that never ends: an
        // initialisation that cannot complete otherwise leaves the shell silently claiming a
        // lease for a renderer that will never exist.
        var initialise = _view.EnsureCoreWebView2Async(
            environment, WebProfiles.OptionsFor(environment, _profileName)).AsTask();
        if (await Task.WhenAny(initialise, Task.Delay(TimeSpan.FromSeconds(20))) != initialise)
        {
            BridgeLog.Write("WebView2 initialisation timed out");
            Status?.Invoke("The web player did not start in time.");
            throw new TimeoutException("WebView2 initialisation timed out");
        }

        await initialise;
        BridgeLog.Write($"WebView2 initialised, browser {_view.CoreWebView2.Environment.BrowserVersionString}");
        var core = _view.CoreWebView2;

        // The page must not install its own media-session handlers: the system transport belongs
        // to this shell, and a page that answered the media keys would be acting without Rust.
        await core.AddScriptToExecuteOnDocumentCreatedAsync(ShellSupport.MediaSessionGuardScript());

        // The bridge shim carries no per-load state, so it is registered once for every document.
        await core.AddScriptToExecuteOnDocumentCreatedAsync(WebView2BridgeShimScript());

        core.WebMessageReceived += OnWebMessage;

        // While music plays the official page installs a beforeunload prompt. In a one-pixel
        // renderer nobody can see or answer it, so the next navigation waits on it forever: the
        // page freezes, NavigationStarting never fires, and Next appears to do nothing. The shell
        // is the one asking to leave, so a leave prompt from the official origin is accepted.
        // Every other dialog is left unanswered, which WebView2 treats as dismissed -- the page
        // gets no way to ask the listener anything through this surface.
        core.Settings.AreDefaultScriptDialogsEnabled = false;
        core.ScriptDialogOpening += (_, args) =>
        {
            var leave = args.Kind == CoreWebView2ScriptDialogKind.Beforeunload && IsOfficialOrigin(args.Uri);
            BridgeLog.Write($"script dialog {args.Kind} from {BridgeLog.Describe(args.Uri)} accepted={leave}");
            if (leave)
            {
                args.Accept();
            }
        };

        // The click that selected a track has necessarily awaited Rust's lease claim before the
        // navigation starts, so Chromium no longer considers it a user gesture. Grant autoplay
        // only to the official origin, only for this request, and never write the decision into
        // the WebView profile. Nothing else obtains a permission through this shell.
        core.PermissionRequested += (_, args) =>
        {
            if (args.PermissionKind == CoreWebView2PermissionKind.Autoplay
                && IsOfficialOrigin(args.Uri))
            {
                args.State = CoreWebView2PermissionState.Allow;
                args.SavesInProfile = false;
                args.Handled = true;
            }
        };

        // Loading the official player is the slowest part of starting a track, and a shell that
        // says nothing during it looks broken rather than busy.
        core.NavigationCompleted += async (_, args) =>
        {
            BridgeLog.Write($"navigation completed success={args.IsSuccess} status={args.WebErrorStatus} "
                + $"at {BridgeLog.Describe(core.Source)}");
            if (!args.IsSuccess)
            {
                // A load that was replaced by the next request is not a failure of anything.
                if (args.WebErrorStatus is CoreWebView2WebErrorStatus.ConnectionAborted
                    or CoreWebView2WebErrorStatus.OperationCanceled)
                {
                    return;
                }

                Status?.Invoke($"The official player did not load ({args.WebErrorStatus}).");
                if (_observerPending && args.NavigationId == _observerNavigation)
                {
                    _observerPending = false;
                    AwaitingStart = false;
                    Failed?.Invoke("The player couldn\u2019t load. Check your connection and try again.");
                }

                return;
            }

            // A document that finished loading before the latest request navigated away from it
            // completes here too. It is not the requested track's, so it gets no observer.
            if (!_observerPending || args.NavigationId != _observerNavigation)
            {
                BridgeLog.Write("navigation completed for a superseded document; no observer installed");
                return;
            }

            var token = _token;
            await ProbePageAsync(core);
            if (token != _token)
            {
                return;
            }

            await InstallObserverAsync(core);
            // Runs beside the Automix check rather than after it; it ends itself.
            var watching = WatchStartAsync(token);
            var song = PreferSongVersionAsync(core);
            await KeepAutomixOffAsync(core);
            await song;
        };

        // Only the official host may run in here. A navigation anywhere else is cancelled rather
        // than followed, so a redirect cannot turn this into a general browser.
        core.NavigationStarting += (_, args) =>
        {
            var allowed = IsOfficialNavigation(args.Uri);
            BridgeLog.Write($"navigation starting {BridgeLog.Describe(args.Uri)} allowed={allowed}");
            if (!allowed)
            {
                args.Cancel = true;
            }
            else if (_observerPending)
            {
                // The latest navigation begun since the request, so a redirect the page makes
                // on the way to the track still ends in the document that is observed.
                _observerNavigation = args.NavigationId;
            }
        };

        _ready = true;
    }

    /// <summary>
    /// Records what the loaded page can actually do, so a silent player can be diagnosed.
    /// </summary>
    /// <remarks>
    /// Each field answers one way the chain can break: the shim not installed, the WebView2
    /// message port absent, no media element yet, or a media element that exists but is paused.
    /// </remarks>
    private async Task ProbePageAsync(CoreWebView2 core)
    {
        try
        {
            var result = await core.ExecuteScriptAsync("""
                (() => {
                  const media = document.querySelector('audio,video');
                  return JSON.stringify({
                    shim: !!window.webkit?.messageHandlers,
                    port: typeof window.chrome?.webview?.postMessage,
                    media: !!media,
                    paused: media ? media.paused : null,
                    readyState: media ? media.readyState : null,
                    title: document.title,
                    href: location.pathname + (new URLSearchParams(location.search).has('v') ? '?v=present' : '?v=absent'),
                  });
                })();
                """);
            BridgeLog.Write($"page probe {result}");
        }
        catch (Exception error)
        {
            BridgeLog.Write($"page probe failed: {error.Message}");
        }
    }

    /// <summary>
    /// Installs the shared observer for the load that just finished, exactly once.
    /// </summary>
    /// <remarks>
    /// Registered as a document-created script, the observer never reported a single sample on
    /// WebView2: the shim beside it was present, the message port worked, a media element existed,
    /// and nothing was posted. The identical script executed once the page had loaded began
    /// reporting at once and the track played -- verified against the running app, with the
    /// bridge log showing accepted samples through a pre-roll advertisement.
    ///
    /// Running after load cannot duplicate reports: the observer samples on a timer and on media
    /// events, so starting it after the page is ready loses nothing but a moment of silence, and
    /// a load that fires NavigationCompleted twice is guarded twice -- once here by the pending
    /// flag, and once in the page by the token, which also refuses a second copy if the page
    /// re-runs its own navigation within the same document.
    /// </remarks>
    private async Task InstallObserverAsync(CoreWebView2 core)
    {
        if (!_observerPending)
        {
            return;
        }

        _observerPending = false;
        var token = ShellSupport.JsStringLiteral(_token);
        var observer = ShellSupport.ObserverScript(_token, _generation, _videoId);
        try
        {
            var outcome = await core.ExecuteScriptAsync(
                "(() => { if (window.__goosicObserverToken === " + token + ") return 'already'; "
                + "window.__goosicObserverToken = " + token + "; "
                + "try { " + observer + " return 'installed'; } catch (error) { return 'threw: ' + error; } })()");
            BridgeLog.Write($"observer {outcome}");
        }
        catch (Exception error)
        {
            BridgeLog.Write($"observer install failed: {error.Message}");
            Status?.Invoke($"Could not attach to the official player: {error.Message}");
        }
    }

    /// <summary>
    /// Watches a loaded page until the requested track is heard, and gives up on one that never starts.
    /// </summary>
    /// <remarks>
    /// See <see cref="Presentation.StartWatch"/> for the rule. Giving up takes the same path as a
    /// track the page replaced without playing: the listener is told, the row is marked, and the
    /// queue moves on. Whatever stopped the page is left exactly as it is -- a prompt inside the
    /// page is never answered from here; the play request is the one the listener's click made.
    /// </remarks>
    private async Task WatchStartAsync(string token)
    {
        var watch = ++_startWatch;
        var started = DateTime.UtcNow;
        var nudged = false;
        while (true)
        {
            await Task.Delay(500);
            if (watch != _startWatch || token != _token)
            {
                return;
            }

            switch (Presentation.StartWatch.Decide(DateTime.UtcNow - started, _heardPlaying, _listenerTookOver, nudged))
            {
                case Presentation.StartWatchAction.Done:
                    AwaitingStart = false;
                    return;
                case Presentation.StartWatchAction.Nudge:
                    nudged = true;
                    await NudgePlayAsync();
                    break;
                case Presentation.StartWatchAction.GiveUp:
                    AwaitingStart = false;
                    _movedOnHandled = true;
                    BridgeLog.Write($"the requested track never started ({_requestedVideoId}, page at {_videoId}); treating it as unplayable");
                    await ProbePageAsync(_view.CoreWebView2);
                    if (watch != _startWatch || token != _token)
                    {
                        return;
                    }

                    PageRefused?.Invoke(_requestedVideoId);
                    StopMovedOnPage();
                    return;
            }
        }
    }

    /// <summary>
    /// Asks the page to play content an advertisement's handoff left paused. The shared end guard
    /// decides when, once per advertisement, and never against a listener's own pause.
    /// </summary>
    internal Task ResumeAfterAdvertisementAsync() => NudgePlayAsync("an advertisement left content paused");

    /// <summary>
    /// Pauses a song the page started by itself after the computer woke. Unlike
    /// <see cref="TogglePauseAsync"/> it only ever pauses, so a sample that arrives after the page
    /// has already stopped cannot turn it into a Play.
    /// </summary>
    internal async Task PauseAfterWakeAsync()
    {
        if (!HasLoadedTrack || _view.CoreWebView2 is null)
        {
            return;
        }

        _listenerTookOver = true;
        _requestedPaused = true;
        RefreshLoading();
        try
        {
            await _view.CoreWebView2.ExecuteScriptAsync(ShellSupport.PauseScript);
        }
        catch (Exception error)
        {
            BridgeLog.Write($"pause after wake failed: {error.GetType().Name}");
        }
    }

    /// <summary>Asks the page to play a track it loaded and left paused.</summary>
    private async Task NudgePlayAsync(string reason = "the page loaded without starting")
    {
        try
        {
            var outcome = await _view.CoreWebView2.ExecuteScriptAsync("""
                (() => {
                  const media = document.querySelector('audio,video');
                  const player = document.getElementById('movie_player');
                  if (media && !media.paused) return 'already playing';
                  if (player && typeof player.playVideo === 'function') { player.playVideo(); return 'asked the player'; }
                  if (media) { void media.play(); return 'asked the media element'; }
                  return 'no media';
                })();
                """);
            BridgeLog.Write($"{reason}; play nudge: {outcome}");
        }
        catch (Exception error)
        {
            BridgeLog.Write($"play nudge failed: {error.GetType().Name}");
        }
    }

    /// <summary>
    /// Turns off the page's Automix, so a track plays to its end.
    /// </summary>
    /// <remarks>
    /// With Automix on, YouTube Music fades into a track of its own choosing some seconds before
    /// the requested one ends. The observer then sees another video, the page is paused, and the
    /// queue moves on -- having cut the song's last seconds. With it off the page plays the track
    /// through and reports its end, and Goosic's queue decides what follows, as it should. The
    /// switch sits in the page's Up Next tab, which renders after the player, so it is looked for
    /// for a while rather than once. This is the renderer's own page, in Goosic's own profile.
    /// </remarks>
    private async Task KeepAutomixOffAsync(CoreWebView2 core)
    {
        var token = _token;
        for (var attempt = 0; attempt < ShellSupport.AutomixAttempts && token == _token; attempt++)
        {
            string outcome;
            try
            {
                outcome = await core.ExecuteScriptAsync(ShellSupport.AutomixOffScript);
            }
            catch (Exception error)
            {
                BridgeLog.Write($"automix check failed: {error.GetType().Name}");
                return;
            }

            if (outcome != "\"absent\"")
            {
                BridgeLog.Write($"automix {outcome}");
                return;
            }

            await Task.Delay(500);
        }
    }

    /// <summary>
    /// Sets the page's Song/Video switch to Song, so a song plays as the song rather than as its
    /// music video.
    /// </summary>
    /// <remarks>
    /// With the switch on Video the page swapped a chosen song for its video before it started,
    /// and could swap that back again, which used to be taken for a refusal. The switch renders
    /// with the player, so it is looked for for a while rather than once.
    /// </remarks>
    private async Task PreferSongVersionAsync(CoreWebView2 core)
    {
        var token = _token;
        for (var attempt = 0; attempt < Presentation.PlaybackOrder.SongVersionAttempts && token == _token; attempt++)
        {
            // Once the requested track is playing, switching versions would change the video
            // under a confirmed load, which reads as the page moving on and skips the song.
            if (_heardPlaying)
            {
                BridgeLog.Write("song version left alone: the requested track is already playing");
                return;
            }

            string? outcome;
            try
            {
                var raw = await core.ExecuteScriptAsync(Presentation.PlaybackOrder.SongVersionScript);
                outcome = JsonSerializer.Deserialize<string>(raw);
            }
            catch (Exception error)
            {
                BridgeLog.Write($"song version check failed: {error.GetType().Name}");
                return;
            }

            if (Presentation.PlaybackOrder.SongVersionSettled(outcome))
            {
                BridgeLog.Write($"song version \"{outcome}\"");
                return;
            }

            await Task.Delay(500);
        }
    }

    /// <summary>The narrowly adapted message port that the shared WebKit observer requires.</summary>
    private static string WebView2BridgeShimScript()
    {
        var handler = ShellSupport.JsStringLiteral(ShellSupport.HandlerName);
        return $$"""
            (() => {
              const name = {{handler}};
              if (window.webkit?.messageHandlers?.[name]) return;
              window.webkit = window.webkit || {};
              window.webkit.messageHandlers = window.webkit.messageHandlers || {};
              window.webkit.messageHandlers[name] = {
                postMessage: (payload) => window.chrome.webview.postMessage(JSON.stringify(payload)),
              };
            })();
            """;
    }

    /// <summary>Whether a URL is one of the official player's controlled subdomains.</summary>
    private static bool IsOfficialNavigation(string value) =>
        Uri.TryCreate(value, UriKind.Absolute, out var target)
        && target.Scheme == Uri.UriSchemeHttps
        && (target.Host == ShellSupport.AllowedHost
            || target.Host.EndsWith("." + ShellSupport.AllowedHost, StringComparison.Ordinal));

    /// <summary>Autoplay is narrower than navigation: only the player origin is trusted.</summary>
    private static bool IsOfficialOrigin(string value) =>
        Uri.TryCreate(value, UriKind.Absolute, out var target)
        && target.Scheme == Uri.UriSchemeHttps
        && target.Host == ShellSupport.AllowedHost;

    /// <summary>Requests a pause or resume from the page that already holds Rust's lease.</summary>
    /// <remarks>
    /// This does not manufacture playback state. The next observer sample is still what changes
    /// the shell's now-playing UI and what Rust receives, so a rejected or ignored page request
    /// cannot be presented as a successful transition.
    /// </remarks>
    internal async Task TogglePauseAsync()
    {
        if (!HasLoadedTrack)
        {
            Status?.Invoke("Choose a track to begin.");
            return;
        }

        // While a switch is being decided the page holds a video nobody asked for, which the
        // observer keeps paused; the press is the listener's intent for the version that follows.
        if (_resolvingSwitch)
        {
            _pauseAfterSwitch = !_pauseAfterSwitch;
            BridgeLog.Write($"pause pressed while a switch is decided; the next load starts paused={_pauseAfterSwitch}");
            return;
        }

        // From here a silent page is the listener's choice, not a track that failed to start. A
        // press also supersedes a pause carried over from a swapped song, so a Play here is not
        // paused again by the first report it produces.
        _listenerTookOver = true;
        _startPaused = false;
        _pauseNextAdvance = false;
        AwaitingStart = false;

        try
        {
            // The element is the one the observer reports on, not merely the first in the page,
            // which YouTube Music can leave paused while another carries the track.
            var state = await _view.CoreWebView2.ExecuteScriptAsync(
                "(() => { const media = " + ShellSupport.ActiveMediaElementScript
                + "; return !media ? 'no-media' : (media.paused ? 'paused' : 'playing'); })()");
            switch (state)
            {
                case "\"no-media\"":
                    Status?.Invoke("The official player is still loading. Try again shortly.");
                    return;
                case "\"paused\"":
                    _requestedPaused = false;
                    RefreshLoading();
                    // The shared script retries a play the page interrupted and answers the
                    // "still listening?" prompt. A bare play() was fired and forgotten: when the
                    // page interrupted it, nothing asked again and nothing said why.
                    await _view.CoreWebView2.ExecuteScriptAsync(ShellSupport.ListenerPlayScript);
                    _ = ReportPlayOutcomeAsync(_token);
                    return;
                default:
                    _requestedPaused = true;
                    RefreshLoading();
                    await _view.CoreWebView2.ExecuteScriptAsync(ShellSupport.PauseScript);
                    return;
            }
        }
        catch (Exception error)
        {
            Status?.Invoke($"Could not control the official player: {error.Message}");
        }
    }

    /// <summary>
    /// Reads what the listener's play request concluded, once its retries have had time to run.
    /// </summary>
    /// <remarks>
    /// WebView2 answers a script that returns a promise with an empty object, so the play script
    /// leaves its answer in the page and this collects it. Only a refusal is worth saying; the
    /// next observer sample is still what shows the track playing.
    /// </remarks>
    private async Task ReportPlayOutcomeAsync(string token)
    {
        await Task.Delay(TimeSpan.FromSeconds(2.5));
        if (token != _token || _view.CoreWebView2 is null)
        {
            return;
        }

        try
        {
            var raw = await _view.CoreWebView2.ExecuteScriptAsync(ShellSupport.PlayOutcomeScript);
            var outcome = JsonSerializer.Deserialize<string>(raw) ?? "";
            BridgeLog.Write($"listener play: {outcome}");
            if (outcome.StartsWith("failed:", StringComparison.Ordinal))
            {
                var name = outcome["failed:".Length..];
                Status?.Invoke($"The official player refused to start ({name}). Press Play again.");
            }
        }
        catch (Exception error)
        {
            BridgeLog.Write($"play outcome check failed: {error.GetType().Name}");
        }
    }

    /// <summary>
    /// Feeds a believed sample to the stall watch and does what it asks: seek in place, load the
    /// song again at the same position, or say the page stopped it. The Mac and Linux follow the
    /// same rule from goosic-shell-support.
    /// </summary>
    private void WatchForStall(BridgeEvent sample)
    {
        if (_resumeAfterStall is double resume && sample is { State: "playing", IsAdvertisement: false })
        {
            _resumeAfterStall = null;
            BridgeLog.Write($"resuming the reloaded song at {resume:F0}s");
            _ = SeekAsync(resume);
        }

        var action = _stallWatch.Observe(sample.State, sample.CurrentTime, sample.Duration, sample.IsAdvertisement, _requestedPaused);
        switch (action.Kind)
        {
            case Presentation.StallActionKind.Reseek when action.Position is double at:
                BridgeLog.Write($"the song stalled at {at:F0}s; seeking in place to restart it");
                _ = SeekAsync(at);
                break;
            case Presentation.StallActionKind.Reload:
                var loadId = _videoId;
                if (loadId.Length == 0)
                {
                    break;
                }

                BridgeLog.Write($"the song is still stalled; loading it again at {action.Position ?? 0:F0}s");
                _resumeAfterStall = action.Position;
                // After this message, as on the Mac: the load resets what has been heard of the
                // song before its first await, and the rest of this stale sample would then mark
                // the replacement as already playing and stop its start being watched.
                var requested = _requestedVideoId;
                var paused = _requestedPaused;
                var token = _token;
                _view.DispatcherQueue.TryEnqueue(() =>
                {
                    if (token == _token && loadId == _videoId)
                    {
                        _ = StartAsync(loadId, requested, paused, stallReload: true);
                    }
                });
                break;
            case Presentation.StallActionKind.SayStopped:
                BridgeLog.Write($"the page stopped the song at {sample.CurrentTime:F0}s (state={sample.State})");
                SetPlaybackStopped(_stallWatch.Message(sample.IsAdvertisement) ?? "");
                break;
            case Presentation.StallActionKind.Recovered:
                BridgeLog.Write("the song is moving again");
                SetPlaybackStopped(null);
                break;
        }
    }

    /// <summary>Records whether the page has stopped the song, and tells the window once per change.</summary>
    private void SetPlaybackStopped(string? message)
    {
        var stopped = message is not null;
        if (stopped == _playbackStopped)
        {
            return;
        }

        _playbackStopped = stopped;
        RefreshLoading();
        PlaybackStopped?.Invoke(string.IsNullOrEmpty(message) ? null : message);
    }

    /// <summary>Requests a bounded seek; the next bridge sample remains the source of truth.</summary>
    internal async Task SeekAsync(double position)
    {
        if (!HasLoadedTrack || !double.IsFinite(position) || position < 0)
        {
            return;
        }

        try
        {
            var requested = position.ToString(System.Globalization.CultureInfo.InvariantCulture);
            await _view.CoreWebView2.ExecuteScriptAsync($$"""
                (() => {
                  const media = document.querySelector('audio,video');
                  if (!media || !Number.isFinite(media.duration) || media.duration <= 0) return 'not-seekable';
                  const target = Math.min(Math.max({{requested}}, 0), media.duration);
                  const player = document.getElementById('movie_player');
                  if (player && typeof player.seekTo === 'function') { player.seekTo(target, true); return 'seek-requested'; }
                  media.currentTime = target;
                  return 'seek-requested';
                })();
                """);
        }
        catch (Exception error)
        {
            Status?.Invoke($"Could not seek in the official player: {error.Message}");
        }
    }

    /// <summary>Requests a clamped page volume without treating that request as confirmed state.</summary>
    /// <summary>
    /// Sets the volume, and remembers it as the listener's choice.
    /// </summary>
    /// <remarks>
    /// Every track is a new page, and a new page starts at whatever volume YouTube Music keeps for
    /// itself -- so the level the listener chose was lost on some track changes. The choice is kept
    /// here and put back whenever a report shows the page has drifted from it.
    /// </remarks>
    internal async Task SetVolumeAsync(double volume)
    {
        if (!double.IsFinite(volume))
        {
            return;
        }

        _preferredVolume = Math.Clamp(volume, 0, 1);
        if (_preferredVolume > 0)
        {
            _preferredMuted = false;
        }

        await ApplyPreferredVolumeAsync();
    }

    /// <summary>
    /// Makes the next page start at the chosen volume instead of correcting it once it is playing.
    /// </summary>
    /// <remarks>
    /// Correcting after the first report left each new track at 100 for about a second before it
    /// dropped to the listener's level. Setting the level once as a media element loaded was not
    /// enough either: the player applies its own volume afterwards. This is the macOS shell's
    /// <c>OfficialVolumeBootstrap</c>: installed before the document runs, it holds every media
    /// element's volume and mute setters and its <c>play</c> to the listener's level, so whatever
    /// the page sets, the first sound is already at that level. The host changes the level through
    /// <c>window.goosicSetVolumePreference</c>. The preference applies to advertisements too.
    /// </remarks>
    private async Task PrimeVolumeAsync(CoreWebView2 core)
    {
        if (_preferredVolume is not { } volume)
        {
            return;
        }

        if (_volumePrimerId is not null)
        {
            core.RemoveScriptToExecuteOnDocumentCreated(_volumePrimerId);
            _volumePrimerId = null;
        }

        var level = volume.ToString(System.Globalization.CultureInfo.InvariantCulture);
        var muted = _preferredMuted ? "true" : "false";
        try
        {
            _volumePrimerId = await core.AddScriptToExecuteOnDocumentCreatedAsync($$"""
                (() => {
                  if (location.hostname !== 'music.youtube.com') return;
                  let preferred = {{level}}, intendedMute = {{muted}};
                  // Above any rounding the audio sink adds on the way back, far below anything audible.
                  const TOLERANCE = 0.001;
                  // The player's own saved level, so its first choice is already the right one.
                  try {
                    const now = Date.now();
                    const data = JSON.stringify({ volume: Math.round(preferred * 100), muted: intendedMute });
                    localStorage.setItem('yt-player-volume', JSON.stringify({ data, expiration: now + 2592000000, creation: now }));
                    sessionStorage.setItem('yt-player-volume', JSON.stringify({ data, creation: now }));
                  } catch (_) {}
                  const proto = HTMLMediaElement.prototype;
                  const volume = Object.getOwnPropertyDescriptor(proto, 'volume');
                  const muted = Object.getOwnPropertyDescriptor(proto, 'muted');
                  const originalPlay = proto.play;
                  // Changes only what differs, and never mutes on the way. Muting, setting the
                  // level and unmuting cut a playing song to silence and back on every step of
                  // the slider, which was heard as crackling while the volume moved. Muting
                  // goes first and unmuting last, so the old level is never heard at the new state.
                  // Apply every new preference exactly once per element. Use the tolerance only
                  // for sink feedback at the same preference, not for changes to the slider.
                  const applied = new WeakMap();
                  const applying = new WeakSet();
                  function apply(media) {
                    if (applying.has(media)) return;
                    applying.add(media);
                    try {
                      // Some sinks report a tiny offset even at zero. Mute before setting zero
                      // so that tolerating the offset cannot leak sound; unmute after setting gain.
                      const shouldMute = intendedMute || preferred === 0;
                      const isMuted = muted.get.call(media);
                      if (shouldMute && !isMuted) muted.set.call(media, true);
                      const current = volume.get.call(media);
                      const previous = applied.get(media);
                      const changed = previous?.requested !== preferred;
                      if (current !== preferred && (changed ||
                          (current !== previous.reflected && Math.abs(current - preferred) > TOLERANCE))) {
                        volume.set.call(media, preferred);
                        applied.set(media, { requested: preferred, reflected: volume.get.call(media) });
                      } else if (changed) {
                        applied.set(media, { requested: preferred, reflected: current });
                      }
                      if (!shouldMute && isMuted) muted.set.call(media, false);
                    } finally {
                      applying.delete(media);
                    }
                  }
                  Object.defineProperty(proto, 'volume', {
                    ...volume,
                    set(value) {
                      apply(this);
                    }
                  });
                  Object.defineProperty(proto, 'muted', {
                    ...muted,
                    set(value) {
                      apply(this);
                    }
                  });
                  proto.play = function(...args) { apply(this); return originalPlay.apply(this, args); };
                  // Live lists the engine keeps current, so applying the preference to every
                  // element searches nothing and allocates nothing, however often the page changes.
                  const videos = document.getElementsByTagName('video');
                  const audios = document.getElementsByTagName('audio');
                  const applyAll = () => {
                    for (let index = 0; index < videos.length; index++) apply(videos[index]);
                    for (let index = 0; index < audios.length; index++) apply(audios[index]);
                  };
                  window.goosicSetVolumePreference = (value, mute) => {
                    if (Number.isFinite(value)) preferred = Math.min(1, Math.max(0, value));
                    if (typeof mute === 'boolean') intendedMute = mute;
                    applyAll();
                  };
                  for (const name of ['loadstart', 'loadedmetadata', 'play', 'volumechange']) {
                    document.addEventListener(name, (event) => {
                      if (event.target instanceof HTMLMediaElement) apply(event.target);
                    }, true);
                  }
                  // A new element or a new source gets the preference before it can be heard.
                  // Class changes are not watched: they mattered only while advertisements were
                  // exempt from the preference, and the page changes classes all the time.
                  new MutationObserver(applyAll).observe(document, {
                    subtree: true, childList: true, attributes: true, attributeFilter: ['src']
                  });
                  applyAll();
                })();
                """);
        }
        catch (Exception error)
        {
            BridgeLog.Write($"volume primer failed: {error.Message}");
        }
    }

    /// <summary>Adopts a remembered volume without touching the page, for the first track to start at.</summary>
    internal void RestoreVolume(double volume, bool muted)
    {
        if (double.IsFinite(volume))
        {
            _preferredVolume = Math.Clamp(volume, 0, 1);
            _preferredMuted = muted;
        }
    }

    internal bool PreferredMuted => _preferredMuted;

    private bool _volumeApplying;
    private bool _volumeApplyPending;

    /// <summary>Puts the chosen volume and mute on the page, one script at a time.</summary>
    /// <remarks>
    /// A slider drag raises dozens of changes a second. Each used to queue its own page script, so
    /// the page worked through stale levels after the thumb had stopped. While one is running,
    /// later changes only mark the preference dirty, and the latest is sent once it finishes.
    /// </remarks>
    private async Task ApplyPreferredVolumeAsync()
    {
        if (_volumeApplying)
        {
            _volumeApplyPending = true;
            return;
        }

        _volumeApplying = true;
        try
        {
            do
            {
                _volumeApplyPending = false;
                await SendPreferredVolumeAsync();
            }
            while (_volumeApplyPending);
        }
        finally
        {
            _volumeApplying = false;
        }
    }

    private async Task SendPreferredVolumeAsync()
    {
        if (!HasLoadedTrack || _preferredVolume is not { } volume)
        {
            return;
        }

        var level = volume.ToString(System.Globalization.CultureInfo.InvariantCulture);
        var muted = _preferredMuted ? "true" : "false";
        try
        {
            await _view.CoreWebView2.ExecuteScriptAsync($$"""
                (() => {
                  const level = {{level}}, muted = {{muted}};
                  // The primer holds the media element to its preference; tell it the new one
                  // first, or it would put the old level straight back.
                  if (typeof window.goosicSetVolumePreference === 'function') {
                    window.goosicSetVolumePreference(level, muted);
                  }
                  const player = document.getElementById('movie_player');
                  if (player && typeof player.setVolume === 'function') {
                    player.setVolume(Math.round(level * 100));
                    if (muted || level === 0) player.mute(); else player.unMute();
                    return 'volume-requested';
                  }
                  const media = document.querySelector('audio,video');
                  if (!media) return 'no-media';
                  media.volume = level; media.muted = muted || level === 0; return 'volume-requested';
                })();
                """);
        }
        catch (Exception error)
        {
            Status?.Invoke($"Could not set official-player volume: {error.Message}");
        }
    }

    /// <summary>Requests mute inversion; bridge samples publish the result.</summary>
    internal async Task ToggleMutedAsync()
    {
        _preferredVolume ??= 1;
        _preferredMuted = !_preferredMuted;
        await ApplyPreferredVolumeAsync();
    }

    private void OnWebMessage(CoreWebView2 sender, CoreWebView2WebMessageReceivedEventArgs args)
    {
        string body;
        try
        {
            body = args.TryGetWebMessageAsString();
        }
        catch (ArgumentException)
        {
            // Not a string message, so not one of ours.
            BridgeLog.Write("message ignored: not a string");
            return;
        }

        if (body.Length > ShellSupport.MaxBodyBytes)
        {
            BridgeLog.Write($"message ignored: {body.Length} bytes is over the limit");
            return;
        }

        var verdictJson = ShellSupport.ValidateEvent(body, _token, _generation, _videoId, _lastSequence);
        var verdict = JsonSerializer.Deserialize<BridgeVerdict>(verdictJson, ServiceProtocol.Json);
        if (verdict is null)
        {
            return;
        }

        if (!verdict.Accepted || verdict.Event is null)
        {
            // Kept quiet on screen: a superseded document reports for a moment after every load,
            // and saying so each time would be noise rather than information.
            if (verdict.Reason != _lastRejection)
            {
                _lastRejection = verdict.Reason;
                BridgeLog.Write($"message rejected: {verdict.Reason}");
            }

            NoticeStrayTrack(verdict.Reason);
            return;
        }

        _strayReports = 0;
        WatchForStall(verdict.Event);
        _lastBuffering = (verdict.Event.Buffering ?? false) && !_playbackStopped;
        RefreshLoading();
        if (verdict.Event.State == "playing")
        {
            // An advertisement counts: the page is working, and the track follows it.
            _heardPlaying = true;
            AwaitingStart = false;
        }

        if (verdict.Event is { State: "playing", Duration: > 0, IsAdvertisement: false })
        {
            _heardRequested = true;
        }

        if (verdict.Event.State == "paused" && _lastState == "playing")
        {
            _ = NoticeIdlePromptAsync();
        }

        // A playing page reports about six times a second. Every change of state is recorded, and
        // otherwise one sample every few seconds, which is enough to follow a play without the
        // log filling, and turning over, within minutes.
        var now = DateTime.UtcNow;
        if (verdict.Event.State != _lastState || verdict.Event.IsAdvertisement != _lastLoggedAd
            || now - _lastSampleLogged >= TimeSpan.FromSeconds(5))
        {
            _lastSampleLogged = now;
            _lastLoggedAd = verdict.Event.IsAdvertisement;
            BridgeLog.Write($"sample accepted seq={verdict.Event.Sequence} state={verdict.Event.State} "
                + $"t={verdict.Event.CurrentTime:F1}/{verdict.Event.Duration:F1} ad={verdict.Event.IsAdvertisement} vol={verdict.Event.Volume:F2}");
        }

        if (_startPaused && verdict.Event is { State: "playing", IsAdvertisement: false })
        {
            _startPaused = false;
            BridgeLog.Write("pausing the replacement version, as the listener asked while it was decided");
            _ = PauseMediaAsync();
        }

        _lastState = verdict.Event.State;
        _lastSequence = verdict.Event.Sequence;
        KeepPreferredVolume(verdict.Event);
        Sampled?.Invoke(verdict.Event);
        _ = ReportSampleAsync(verdict.Event);
    }

    /// <summary>
    /// Stops the page when it has started a track nobody asked for, and says the requested one is over.
    /// </summary>
    /// <remarks>
    /// When a track ends, YouTube Music's own page moves straight on to a track from its own
    /// automix, so the observer never reports the requested one as ended -- it reports a different
    /// video. Those reports are refused, correctly, but refusing them left the page playing its own
    /// choice without a lease that covered it, and the queue never learned the song had finished.
    ///
    /// The rules only say "describes another video" after the token and generation have both
    /// matched, so the report is from this document under this lease. Two in a row is the page
    /// having moved on rather than a single report racing a navigation. The page is paused at once
    /// -- the track Rust did not approve must not keep sounding -- and the queue decides what plays.
    /// </remarks>
    private void NoticeStrayTrack(string? reason)
    {
        const string prefix = "it describes ";
        if (_movedOnHandled || _videoId.Length == 0 || reason is null
            || !reason.StartsWith(prefix, StringComparison.Ordinal))
        {
            return;
        }

        var described = reason[prefix.Length..].Split(',')[0];
        if (!ShellSupport.IsValidVideoId(described) || described == _videoId || ++_strayReports < 2)
        {
            return;
        }

        _movedOnHandled = true;
        if (!_heardRequested)
        {
            // Nothing of the requested track has played, so this cannot be its end. It is either
            // the same song under another id, or the page giving up on an unplayable one.
            _ = ResolveEarlySwitchAsync(_videoId, described);
            return;
        }

        StopMovedOnPage();
    }

    private async Task ResolveEarlySwitchAsync(string requested, string described)
    {
        _resolvingSwitch = true;
        _pauseAfterSwitch = false;
        try
        {
            await ResolveEarlySwitchCoreAsync(requested, described).ConfigureAwait(true);
        }
        finally
        {
            _resolvingSwitch = false;
        }
    }

    private async Task ResolveEarlySwitchCoreAsync(string requested, string described)
    {
        var title = "";
        try
        {
            var raw = await _view.CoreWebView2.ExecuteScriptAsync("""
                (() => {
                  const data = document.getElementById('movie_player')?.getVideoData?.();
                  return data && data.video_id ? String(data.title || '') : '';
                })();
                """);
            title = JsonSerializer.Deserialize<string>(raw) ?? "";
        }
        catch (Exception error)
        {
            BridgeLog.Write($"could not read the page's title: {error.GetType().Name}");
        }

        // The page may have been replaced while the title was read.
        if (requested != _videoId)
        {
            return;
        }

        // The listener's choice may be replaced by another version of it a bounded number of
        // times: the page can swap a song for its video and the video back for the song, but a
        // page that keeps swapping is going round in circles.
        if (Presentation.PlaybackOrder.MayAdopt(_adoptions)
            && IsSubstitute?.Invoke(_requestedVideoId, described, title) == true)
        {
            // The substitute is loaded afresh, under its own id and a new lease. Adopting it in
            // place could never play: the observer in this document was built for the id first
            // asked for, and pauses anything else the moment it starts -- which is its job, and
            // is why an accepted substitute used to sit paused at 0:00 for as long as it was left.
            _adoptions++;
            BridgeLog.Write($"the page swapped {requested} for another version of the song ({described}, swap {_adoptions}); loading that version");
            _lastRejection = null;
            // The decision is made: a press from here belongs to the new load, as an ordinary one.
            var startPaused = _pauseAfterSwitch;
            _resolvingSwitch = false;
            await StartAsync(described, _requestedVideoId, startPaused).ConfigureAwait(true);
            return;
        }

        BridgeLog.Write($"the page replaced a track that never played with {described} (\"{title}\"); treating it as unplayable");
        // A pause pressed while this was decided holds for the track the queue moves on to.
        _pauseNextAdvance = _pauseAfterSwitch;
        PageRefused?.Invoke(_requestedVideoId);
        StopMovedOnPage();
    }

    /// <summary>Pauses whatever the page is playing; the next report confirms it.</summary>
    private async Task PauseMediaAsync()
    {
        try
        {
            await _view.CoreWebView2.ExecuteScriptAsync("""
                (() => {
                  const player = document.getElementById('movie_player');
                  if (player && typeof player.pauseVideo === 'function') player.pauseVideo();
                  document.querySelectorAll('audio,video').forEach((media) => media.pause());
                })();
                """);
        }
        catch (Exception error)
        {
            BridgeLog.Write($"could not pause the replacement version: {error.GetType().Name}");
        }
    }

    private void StopMovedOnPage()
    {
        BridgeLog.Write("the page moved on to its own track; pausing it and advancing the queue");
        _ = _view.CoreWebView2?.ExecuteScriptAsync("""
            (() => {
              const player = document.getElementById('movie_player');
              if (player && typeof player.pauseVideo === 'function') player.pauseVideo();
              document.querySelectorAll('audio,video').forEach((media) => media.pause());
            })();
            """);
        PageMovedOn?.Invoke(_videoId);
    }

    /// <summary>Restores the chosen volume when a report shows the page has moved away from it.</summary>
    private void KeepPreferredVolume(BridgeEvent sample)
    {
        // Loudness follows the listener's choice for both advertisements and content.
        if (_preferredVolume is not { } volume
            || (Math.Abs(sample.Volume - volume) < 0.02 && sample.Muted == (_preferredMuted || volume == 0))
            || DateTime.UtcNow - _lastVolumeFix < TimeSpan.FromMilliseconds(900))
        {
            return;
        }

        _lastVolumeFix = DateTime.UtcNow;
        _ = ApplyPreferredVolumeAsync();
    }

    /// <summary>Tells Rust what the page confirmed.</summary>
    /// <remarks>
    /// An advertisement is reported as a marker. It is information, never something to skip:
    /// bypassing it is one of the things this project does not do.
    /// </remarks>
    private async Task ReportSampleAsync(BridgeEvent sample)
    {
        try
        {
            var payload = new System.Text.Json.Nodes.JsonObject
            {
                ["owner"] = "officialWebView",
                ["generation"] = _generation,
                ["sequence"] = sample.Sequence,
            };
            if (sample.IsAdvertisement)
            {
                payload["marker"] = "advertisement";
            }

            await _client.RequestAsync("playback.sample", payload).ConfigureAwait(true);
        }
        catch (ServiceRefusedException refused)
        {
            Status?.Invoke($"Rust rejected a sample: {refused.Message}");
        }
        catch (ServiceUnavailableException)
        {
            // The transport reports its own loss; nothing useful to add per sample.
        }
    }
}
