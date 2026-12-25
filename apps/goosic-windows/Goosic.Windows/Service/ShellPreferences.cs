using System;
using System.IO;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Goosic.Windows.Service;

/// <summary>Where the window was, so it reopens there.</summary>
internal sealed record WindowPlacement(int X, int Y, int Width, int Height, bool Maximized, bool SidebarHidden);

/// <summary>
/// Preferences about this Windows program rather than about listening.
/// </summary>
/// <remarks>
/// Listening preferences — what plays, what is hidden, where Goosic opens — are Rust's and shared
/// by every shell. These are not: a tray icon, a Run-key entry, a toast, a Discord pipe, window
/// geometry, and Windows' EcoQoS are how this program behaves on this operating system, and a
/// field for each in the shared store would be a promise every other shell had to answer. They
/// live beside the shell's other local state, in <c>%LOCALAPPDATA%\Goosic\windows-shell.json</c>.
/// </remarks>
internal static class ShellPreferences
{
    private static readonly string StorePath = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Goosic", "windows-shell.json");

    private static readonly Lazy<JsonObject> Store = new(Load);

    /// <summary>Closing the window hides it to the notification area and keeps the music playing.</summary>
    internal static bool CloseToTray { get => Read("closeToTray", false); set => Write("closeToTray", value); }

    /// <summary>A small Windows notification when the song changes while Goosic is not in front.</summary>
    internal static bool NowPlayingNotifications { get => Read("nowPlayingNotifications", false); set => Write("nowPlayingNotifications", value); }

    /// <summary>Show the playing song on the listener's Discord profile.</summary>
    internal static bool DiscordStatus { get => Read("discordStatus", false); set => Write("discordStatus", value); }

    /// <summary>Reopen at the same size, position and sidebar state.</summary>
    internal static bool RememberWindow { get => Read("rememberWindow", true); set => Write("rememberWindow", value); }

    /// <summary>
    /// EcoQoS for this process and no decorative motion. WebView2's low-memory target is not part
    /// of it: Microsoft means it for an inactive WebView, and the player's is always playing.
    /// </summary>
    internal static bool EfficiencyMode { get => Read("efficiencyMode", false); set => Write("efficiencyMode", value); }

    /// <summary>
    /// Shows the technical side of what goes wrong. Off, a listener sees one plain sentence;
    /// on, they see the detail too. The log records everything either way.
    /// </summary>
    internal static bool DebugMode { get => Read("debugMode", false); set => Write("debugMode", value); }

    /// <summary>The last year whose Christmas greeting opened by itself, or 0.</summary>
    internal static int GreetedChristmas
    {
        get
        {
            try
            {
                return Store.Value["greetedChristmas"]?.GetValue<int>() ?? 0;
            }
            catch (Exception error) when (error is InvalidOperationException or FormatException)
            {
                return 0;
            }
        }
        set
        {
            Store.Value["greetedChristmas"] = value;
            Save();
        }
    }

    /// <summary>
    /// How see-through the sidebar, floating bars and menus are, 0 (solid) to 100. See
    /// <see cref="Presentation.MaterialTransparency"/>; the default is the material as designed.
    /// </summary>
    internal static int MaterialTransparency
    {
        get
        {
            try
            {
                return Presentation.MaterialTransparency.Sanitize(Store.Value["materialTransparency"]?.GetValue<int>());
            }
            catch (Exception error) when (error is InvalidOperationException or FormatException)
            {
                return Presentation.MaterialTransparency.Default;
            }
        }
        set
        {
            Store.Value["materialTransparency"] = Presentation.MaterialTransparency.Sanitize(value);
            Save();
        }
    }

    /// <summary>
    /// Sidebar destinations the listener hid. Kept here rather than in the shared settings store
    /// until <c>goosic-shell-support</c> owns the list of hideable destinations for every shell.
    /// </summary>
    internal static System.Collections.Generic.IReadOnlyList<string> HiddenSidebarItems
    {
        get
        {
            try
            {
                return Presentation.SidebarCustomization.Sanitize(Store.Value["hiddenSidebarItems"]?.Deserialize<string[]>());
            }
            catch (JsonException)
            {
                return [];
            }
        }
        set
        {
            Store.Value["hiddenSidebarItems"] = JsonSerializer.SerializeToNode(value);
            Save();
        }
    }

    /// <summary>What the listener pinned to the top of the sidebar, in their order. Ids and titles only.</summary>
    internal static System.Collections.Generic.IReadOnlyList<Presentation.SidebarPin> SidebarPins
    {
        get
        {
            try
            {
                return Presentation.SidebarCustomization.Sanitize(
                    Store.Value["sidebarPins"]?.Deserialize<Presentation.SidebarPin?[]>());
            }
            catch (JsonException)
            {
                return [];
            }
        }
        set
        {
            Store.Value["sidebarPins"] = JsonSerializer.SerializeToNode(value);
            Save();
        }
    }

    /// <summary>The last few searches, newest first, offered when the search box opens.</summary>
    internal static System.Collections.Generic.IReadOnlyList<string> RecentSearches
    {
        get
        {
            try
            {
                return Store.Value["recentSearches"]?.Deserialize<string[]>() ?? [];
            }
            catch (JsonException)
            {
                return [];
            }
        }
        set
        {
            Store.Value["recentSearches"] = JsonSerializer.SerializeToNode(value);
            Save();
        }
    }

    internal static WindowPlacement? Placement
    {
        get
        {
            try
            {
                return Store.Value["window"]?.Deserialize<WindowPlacement>();
            }
            catch (JsonException)
            {
                return null;
            }
        }
        set
        {
            Store.Value["window"] = value is null ? null : JsonSerializer.SerializeToNode(value);
            Save();
        }
    }

    private static bool Read(string name, bool fallback)
    {
        try
        {
            return Store.Value[name]?.GetValue<bool>() ?? fallback;
        }
        catch (InvalidOperationException)
        {
            return fallback;
        }
    }

    private static void Write(string name, bool value)
    {
        Store.Value[name] = value;
        Save();
    }

    private static void Save()
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(StorePath)!);
            File.WriteAllText(StorePath, Store.Value.ToJsonString());
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            BridgeLog.Write($"shell preferences not saved: {error.Message}");
        }
    }

    private static JsonObject Load()
    {
        try
        {
            return File.Exists(StorePath) && JsonNode.Parse(File.ReadAllText(StorePath)) is JsonObject stored
                ? stored
                : [];
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or JsonException)
        {
            BridgeLog.Write($"shell preferences unreadable: {error.Message}");
            return [];
        }
    }
}
