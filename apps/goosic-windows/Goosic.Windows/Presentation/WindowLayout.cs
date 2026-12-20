using System;

namespace Goosic.Windows.Presentation;

public enum WindowWidthClass { Narrow, Medium, Wide }

/// <summary>What the window looks like at a given width, decided without touching a control.</summary>
/// <remarks>
/// Kept apart from <c>MainWindow</c> so the breakpoints can be tested: a wrong threshold shows up
/// as a clipped pill or a sidebar covering the page, which no compiler notices.
/// </remarks>
public static class WindowLayout
{
    public const double NarrowBelow = 820;
    public const double WideFrom = 1200;
    public const double PanelGap = 8;
    public const double ContentGutter = 26;
    public const double SidebarRailWidth = 64;

    /// <summary>The original 480-pixel window's player space, plus the persistent rail and its gap.</summary>
    public const double MinimumWidth = 480 + SidebarRailWidth + PanelGap;

    /// <summary>How far the pill floats from the panels and the window's edge on either side.</summary>
    public const double PlayerEdgeClearance = 20;

    /// <summary>The pill's width where there is room: the macOS player's, from <c>docs/UI_DESIGN.md</c>.</summary>
    public const double PlayerMaximumWidth = 740;

    /// <summary>
    /// The narrowest pill that holds everything on one row: its padding, the five transport
    /// buttons, the five utility buttons, the gaps between the three groups and a title still
    /// long enough to read.
    /// </summary>
    public const double PlayerSingleRowMinimum = 540;

    /// <summary>
    /// What the two-row pill needs: 174 transport, 176 utilities, 32 padding, 36 column gaps and
    /// a 2-pixel border. The minimum window must also allow for native window borders.
    /// </summary>
    public const double PlayerTwoRowMinimum = 420;
    public const double MinimumHeight = 560;

    public static WindowWidthClass Classify(double width) => width switch
    {
        < NarrowBelow => WindowWidthClass.Narrow,
        < WideFrom => WindowWidthClass.Medium,
        _ => WindowWidthClass.Wide,
    };

    public static double SidebarWidth(WindowWidthClass widthClass, double windowWidth) => widthClass switch
    {
        WindowWidthClass.Wide => 280,
        WindowWidthClass.Medium => 236,
        _ => Math.Max(220, Math.Min(280, windowWidth - 32)),
    };

    public static double SidePanelWidth(WindowWidthClass widthClass, double windowWidth) =>
        widthClass == WindowWidthClass.Wide ? 360 : Math.Max(280, Math.Min(340, windowWidth - 24));

    /// <summary>
    /// From this width the expanded sidebar is docked: it is open by default and reserves its
    /// width, so the page and player reflow beside it. Below it the rail is the default and the
    /// expanded panel is a temporary overlay. 1008 is WinUI's own adaptive navigation breakpoint
    /// (<c>NavigationView</c> with <c>PaneDisplayMode="Auto"</c>).
    /// </summary>
    public const double DockedSidebarFrom = 1008;

    /// <summary>
    /// Whether a window this wide docks the expanded sidebar, given how much the side panel
    /// (Lyrics or Up Next) takes from the right edge.
    /// </summary>
    /// <remarks>
    /// A docked sidebar and an open side panel both take room from the player. Just past the
    /// breakpoint there is not enough for both and the two-row pill, so the sidebar gives way and
    /// becomes the rail until the panel closes; otherwise the player's buttons would clip, and the
    /// player's essential actions are not something a layout may drop.
    /// </remarks>
    public static bool SidebarDocks(double windowWidth, double sidePanelInset = 0) =>
        windowWidth >= DockedSidebarFrom
        && windowWidth - PanelGap - SidebarWidth(Classify(windowWidth), windowWidth) - sidePanelInset
            - 2 * PlayerEdgeClearance >= PlayerTwoRowMinimum;

    /// <summary>
    /// Whether the sidebar is expanded after the window is resized. The listener's own choice
    /// holds while the window stays on the same side of the breakpoint; crossing it restores
    /// that side's default, expanded when docked and the rail otherwise.
    /// </summary>
    public static bool SidebarExpandedAfterResize(bool wasDocked, bool nowDocked, bool expanded) =>
        wasDocked == nowDocked ? expanded : nowDocked;

    /// <summary>The open sidebar's corner radius, matching the Linux shell's floating sidebar.</summary>
    public const double SidebarCornerRadius = 24;

    /// <summary>
    /// How far the page is pushed in by navigation. A docked, expanded sidebar sits flush against
    /// the window's edge and reserves exactly its width; the overlay panel never pushes the page,
    /// and the floating rail reserves its own width plus the gap around it.
    /// </summary>
    public static double NavigationInset(bool docked, bool expanded, double expandedWidth) =>
        PanelGap + (docked && expanded ? expandedWidth : SidebarRailWidth);

    /// <summary>
    /// Where the pill sits and how wide it is, from the window's left edge.
    /// </summary>
    /// <remarks>
    /// Its home is the middle of the page as the page is without the side panel. Opening the
    /// panel does not move it from there while it still clears the panel, because a control that
    /// jumps aside for something it was never under reads as a glitch. Only when the panel would
    /// reach it does it step left, by exactly as much as it has to, and only when there is no
    /// room left to step into does it get narrower.
    /// </remarks>
    public static (double Left, double Width) PlayerPlacement(double windowWidth, double leftInset, double rightInset)
    {
        var nearest = leftInset + PlayerEdgeClearance;
        var farthest = windowWidth - rightInset - PlayerEdgeClearance;
        var width = Math.Clamp(farthest - nearest, 0, PlayerMaximumWidth);
        var home = Math.Max(nearest, (leftInset + windowWidth - width) / 2);
        return (Math.Max(nearest, Math.Min(home, farthest - width)), width);
    }

    /// <summary>Whether the pill, given this much room, puts its buttons on a row under the song.</summary>
    public static bool PlayerUsesTwoRows(double availableWidth) => availableWidth < PlayerSingleRowMinimum;

    /// <summary>On a narrow window the panels float over the page instead of pushing it aside.</summary>
    public static bool PanelsOverlayContent(WindowWidthClass widthClass) => widthClass == WindowWidthClass.Narrow;

    /// <summary>How far the page is pushed in by a panel along one edge.</summary>
    public static double Inset(WindowWidthClass widthClass, bool panelVisible, double panelWidth) =>
        !PanelsOverlayContent(widthClass) && panelVisible ? PanelGap + panelWidth : 0;

    /// <summary>The window's minimum size in raw pixels, which is what the presenter takes.</summary>
    public static (int Width, int Height) MinimumPixels(double rasterizationScale) =>
        ((int)Math.Ceiling(MinimumWidth * rasterizationScale), (int)Math.Ceiling(MinimumHeight * rasterizationScale));
}
