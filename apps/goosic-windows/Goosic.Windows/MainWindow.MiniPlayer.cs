using System;
using System.Runtime.InteropServices;
using Goosic.Windows.Presentation;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Graphics;

namespace Goosic.Windows;

public sealed partial class MainWindow : Window
{
    // ---- Mini player ------------------------------------------------------------------------

    private void OnToggleMiniPlayer(object sender, RoutedEventArgs e) => SetMiniPlayer(!_miniPlayer);

    private bool _miniPlayer;
    private RectInt32? _beforeMiniPlayer;
    private SidePanelContent _paneBeforeMiniPlayer;
    private bool _miniExpanded;
    private double _miniExpandedHeight;
    private bool _miniRevealed;
    private bool _miniFocusInside;
    private bool _miniVolumeOpen;
    private bool _miniSeeking;
    private Microsoft.UI.Dispatching.DispatcherQueueTimer? _miniHide;
    private Microsoft.UI.Dispatching.DispatcherQueueTimer? _miniResize;
    /// <summary>The running resize's frame handler, taken off the timer before another starts.</summary>
    private global::Windows.Foundation.TypedEventHandler<Microsoft.UI.Dispatching.DispatcherQueueTimer, object>? _miniResizeStep;

    /// <summary>Where the side panel lives in the page, kept while the mini player holds it.</summary>
    private readonly record struct SidePanelHome(
        Panel Parent, int Index, Thickness Margin, double Width, HorizontalAlignment Alignment,
        CornerRadius Corners, Thickness Border, Brush? Background);

    private SidePanelHome? _sidePanelHome;

    /// <summary>The mini player's seek gestures, which the slider hides from markup handlers.</summary>
    private void WireMiniPlayer()
    {
        MiniPlayerProgress.AddHandler(UIElement.PointerPressedEvent,
            new PointerEventHandler((_, _) => { _miniSeeking = true; Model.IsScrubbing = true; }), handledEventsToo: true);
        PointerEventHandler done = async (_, _) =>
        {
            if (!_miniSeeking)
            {
                return;
            }

            _miniSeeking = false;
            Model.IsScrubbing = false;
            if (_playback is not null && Model.IsSeekable)
            {
                await SeekToAsync(MiniPlayerProgress.Value);
            }
        };
        MiniPlayerProgress.AddHandler(UIElement.PointerReleasedEvent, done, handledEventsToo: true);
        MiniPlayerProgress.AddHandler(UIElement.PointerCaptureLostEvent, done, handledEventsToo: true);
        MiniPlayerControls.SizeChanged += (_, _) => PlaceMiniPlayerDragStrip();
    }

    /// <summary>
    /// A small always-on-top window with the cover and the controls, as Music's mini player is.
    /// </summary>
    /// <remarks>
    /// The full player stays open beneath the card, transparent and out of reach, so leaving the
    /// mini player lands back in it with nothing reloaded and playback never touched. Lyrics and
    /// Up Next are the side panel itself, moved under the card while the mini player holds it, so
    /// there is one of each to keep in step rather than two.
    /// </remarks>
    private void SetMiniPlayer(bool on)
    {
        if (on == _miniPlayer)
        {
            return;
        }

        _miniPlayer = on;
        if (on)
        {
            _beforeMiniPlayer = new RectInt32(AppWindow.Position.X, AppWindow.Position.Y, AppWindow.Size.Width, AppWindow.Size.Height);
            SetFullPlayerOpen(true);
            HideFullPlayerUnderMiniPlayer(true);
            // The card opens on its own; a panel open in the page comes back when it closes.
            _paneBeforeMiniPlayer = _sidePanel.Content;
            if (_sidePanel.IsOpen)
            {
                _sidePanel.Close();
            }

            AdoptSidePanel(true);
            _miniExpanded = false;
            MiniPlayer.Visibility = Visibility.Visible;
            SetMiniRevealed(false, animate: false);
            SetMiniVolumeOpen(false);
            ApplySidePanel();
            SetTitleBar(MiniPlayerDragStrip);
            AppWindow.SetPresenter(AppWindowPresenterKind.CompactOverlay);
            ResizeMiniPlayer(MiniPlayerLayout.CollapsedHeight, animate: false);
            MiniPlayerPlayButton.Focus(FocusState.Programmatic);
        }
        else
        {
            CancelMiniResize();
            _miniHide?.Stop();
            SetMiniVolumeOpen(false);
            if (_sidePanel.IsOpen)
            {
                _sidePanel.Close();
            }

            MiniPlayer.Visibility = Visibility.Collapsed;
            AdoptSidePanel(false);
            HideFullPlayerUnderMiniPlayer(false);
            AppWindow.SetPresenter(AppWindowPresenterKind.Overlapped);
            ApplyMinimumWindowSize();
            if (_beforeMiniPlayer is { } bounds)
            {
                AppWindow.MoveAndResize(bounds);
            }

            if (_paneBeforeMiniPlayer != SidePanelContent.None)
            {
                _sidePanel.Toggle(_paneBeforeMiniPlayer, available: true);
            }

            ApplySidePanel();
            if (FullPlayer.Visibility == Visibility.Visible)
            {
                SetTitleBar(FullPlayerDragStrip);
                FullPlayerPlayButton.Focus(FocusState.Programmatic);
            }
        }

        MiniPlayerToggle.IsChecked = on;
        ApplyFullPlayerLayout();
    }

    private void HideFullPlayerUnderMiniPlayer(bool hidden)
    {
        FullPlayer.Opacity = hidden ? 0 : 1;
        FullPlayer.IsHitTestVisible = !hidden;
        AutomationProperties.SetAccessibilityView(FullPlayer, hidden ? AccessibilityView.Raw : AccessibilityView.Content);
        // Its lyrics would go on animating unseen.
        _fullLyrics?.SetVisible(!hidden && FullPlayer.Visibility == Visibility.Visible
            && FullPlayerLyrics.Visibility == Visibility.Visible);
    }

    /// <summary>Moves the side panel under the card, stretched to the window, or back to the page.</summary>
    private void AdoptSidePanel(bool mini)
    {
        if (mini)
        {
            if (_sidePanelHome is not null || SidePanel.Parent is not Panel parent)
            {
                return;
            }

            _sidePanelHome = new SidePanelHome(parent, parent.Children.IndexOf(SidePanel), SidePanel.Margin,
                SidePanel.Width, SidePanel.HorizontalAlignment, SidePanel.CornerRadius, SidePanel.BorderThickness,
                SidePanel.Background);
            parent.Children.Remove(SidePanel);
            SidePanel.Margin = new Thickness(0);
            SidePanel.Width = double.NaN;
            SidePanel.HorizontalAlignment = HorizontalAlignment.Stretch;
            SidePanel.CornerRadius = new CornerRadius(0);
            SidePanel.BorderThickness = new Thickness(0);
            SidePanel.Background = null;
            MiniPlayerPaneHost.Child = SidePanel;
            return;
        }

        if (_sidePanelHome is not { } home)
        {
            return;
        }

        _sidePanelHome = null;
        MiniPlayerPaneHost.Child = null;
        SidePanel.Margin = home.Margin;
        SidePanel.Width = home.Width;
        SidePanel.HorizontalAlignment = home.Alignment;
        SidePanel.CornerRadius = home.Corners;
        SidePanel.BorderThickness = home.Border;
        SidePanel.Background = home.Background;
        home.Parent.Children.Insert(Math.Min(home.Index, home.Parent.Children.Count), SidePanel);
    }

    /// <summary>
    /// Mirrors the side panel onto the card's toggles, and grows the window to show it or shrinks
    /// it back to the card. Called from <see cref="ApplySidePanel"/> while the mini player is open.
    /// </summary>
    private void ApplyMiniPlayerPane()
    {
        MiniPlayerLyricsToggle.IsChecked = _sidePanel.Content == SidePanelContent.Lyrics;
        MiniPlayerQueueToggle.IsChecked = _sidePanel.Content == SidePanelContent.Queue;
        var open = _sidePanel.IsOpen;
        MiniPlayerPaneHost.Visibility = open ? Visibility.Visible : Visibility.Collapsed;
        if (open == _miniExpanded)
        {
            return;
        }

        if (!open)
        {
            _miniExpandedHeight = AppWindow.Size.Height / Scale;
        }

        _miniExpanded = open;
        ResizeMiniPlayer(MiniPlayerLayout.Height(open, _miniExpandedHeight), AnimationsEnabled);
    }

    private double Scale => RootGrid.XamlRoot?.RasterizationScale ?? 1.0;

    /// <summary>Grows or shrinks the window from its top edge, eased, over a few frames.</summary>
    private void ResizeMiniPlayer(double height, bool animate)
    {
        CancelMiniResize();
        var scale = Scale;
        var width = (int)Math.Round(MiniPlayerLayout.Width * scale);
        var from = AppWindow.Size.Height / scale;
        if (!animate || Math.Abs(from - height) < 1)
        {
            AppWindow.Resize(new SizeInt32(width, (int)Math.Round(height * scale)));
            return;
        }

        var started = DateTimeOffset.Now;
        _miniResize ??= DispatcherQueue.CreateTimer();
        _miniResize.Interval = TimeSpan.FromMilliseconds(16);
        _miniResize.IsRepeating = true;
        global::Windows.Foundation.TypedEventHandler<Microsoft.UI.Dispatching.DispatcherQueueTimer, object> step = null!;
        step = (timer, _) =>
        {
            var progress = (DateTimeOffset.Now - started) / MiniPlayerLayout.ResizeDuration;
            var now = MiniPlayerLayout.Step(from, height, progress);
            AppWindow.Resize(new SizeInt32(width, (int)Math.Round(now * scale)));
            if (progress >= 1 || !_miniPlayer)
            {
                timer.Stop();
                timer.Tick -= step;
                if (_miniResizeStep == step)
                {
                    _miniResizeStep = null;
                }
            }
        };
        _miniResizeStep = step;
        _miniResize.Tick += step;
        _miniResize.Start();
    }

    /// <summary>
    /// Stops a resize still under way and takes its frame handler off the shared timer, so a
    /// pane toggled again mid-resize animates toward its own height alone. Left on, the earlier
    /// handler kept pulling toward the old height and stopped the timer at its own deadline.
    /// </summary>
    private void CancelMiniResize()
    {
        _miniResize?.Stop();
        if (_miniResize is not null && _miniResizeStep is not null)
        {
            _miniResize.Tick -= _miniResizeStep;
        }

        _miniResizeStep = null;
    }

    // ---- The controls that come out on hover -----------------------------------------------

    private void OnMiniPlayerPointerEntered(object sender, PointerRoutedEventArgs e)
    {
        _miniHide?.Stop();
        SetMiniRevealed(true, AnimationsEnabled);
    }

    /// <summary>
    /// Leaving the card puts the title back after a short grace. The header is also the window's
    /// drag region, and the pointer counts as leaving the content when it moves onto it, so the
    /// cursor's real position decides.
    /// </summary>
    private void OnMiniPlayerPointerExited(object sender, PointerRoutedEventArgs e)
    {
        if (_miniHide is null)
        {
            _miniHide = DispatcherQueue.CreateTimer();
            _miniHide.IsRepeating = false;
            _miniHide.Tick += (_, _) =>
            {
                if (CursorInsideWindow())
                {
                    _miniHide.Start();
                    return;
                }

                if (!_miniFocusInside && !_miniVolumeOpenPinned)
                {
                    SetMiniVolumeOpen(false);
                    SetMiniRevealed(false, AnimationsEnabled);
                }
            };
        }

        _miniHide.Interval = MiniPlayerLayout.HideDelay;
        _miniHide.Start();
    }

    /// <summary>A keyboard or Narrator user reaches the controls without pointing at the card.</summary>
    private void OnMiniPlayerControlsGotFocus(object sender, RoutedEventArgs e)
    {
        _miniFocusInside = true;
        SetMiniRevealed(true, AnimationsEnabled);
    }

    private void OnMiniPlayerControlsLostFocus(object sender, RoutedEventArgs e)
    {
        _miniFocusInside = false;
        if (!CursorInsideWindow())
        {
            OnMiniPlayerPointerExited(sender, null!);
        }
    }

    /// <summary>The volume slider stays out while it is being dragged, wherever the pointer goes.</summary>
    private bool _miniVolumeOpenPinned => MiniPlayerVolume.FocusState == FocusState.Pointer && _miniVolumeOpen;

    /// <summary>The title cross-fades with More and the capsule, as in Music.</summary>
    private void SetMiniRevealed(bool revealed, bool animate)
    {
        if (revealed == _miniRevealed && animate)
        {
            return;
        }

        _miniRevealed = revealed;
        MiniPlayerControls.IsHitTestVisible = revealed;
        MiniPlayerNowPlaying.IsHitTestVisible = !revealed;
        AutomationProperties.SetAccessibilityView(MiniPlayerNowPlaying, revealed ? AccessibilityView.Raw : AccessibilityView.Content);
        Cross(MiniPlayerNowPlaying, revealed ? 0 : 1, animate);
        Cross(MiniPlayerControls, revealed ? 1 : 0, animate);
        PlaceMiniPlayerDragStrip();
    }

    private void Cross(UIElement element, double opacity, bool animate)
    {
        if (!animate || _compositor is null)
        {
            element.Opacity = opacity;
            return;
        }

        FadePlayerElement(element, (float)opacity);
    }

    /// <summary>
    /// The drag region is the header's empty part. Windows makes the whole of it non-client,
    /// controls on top included, so it starts after whichever controls the header is showing.
    /// </summary>
    private void PlaceMiniPlayerDragStrip()
    {
        var leading = _miniRevealed ? MiniPlayerControls.ActualWidth + 8 : MiniPlayerCoverButton.ActualWidth + 8;
        MiniPlayerDragStrip.Margin = new Thickness(Math.Max(leading, 0), 0, 0, 0);
    }

    // ---- The capsule ------------------------------------------------------------------------

    private async void OnMiniPlayerLyrics(object sender, RoutedEventArgs e) =>
        await ToggleSidePanelAsync(SidePanelContent.Lyrics);

    private async void OnMiniPlayerQueue(object sender, RoutedEventArgs e) =>
        await ToggleSidePanelAsync(SidePanelContent.Queue);

    private void OnMiniPlayerVolume(object sender, RoutedEventArgs e) => SetMiniVolumeOpen(!_miniVolumeOpen);

    /// <summary>
    /// Volume turns the capsule into a slider in place: the pane buttons fade out and the slider
    /// grows in from the speaker's side, so nothing else in the card moves.
    /// </summary>
    private void SetMiniVolumeOpen(bool open)
    {
        if (open == _miniVolumeOpen)
        {
            return;
        }

        _miniVolumeOpen = open;

        // Focus inside the slider panel would vanish with it, so it moves to the Volume button
        // that comes back in its place. The buttons show first, since a hidden one takes no focus.
        var focused = open ? FocusState.Unfocused
            : MiniPlayerVolume.FocusState != FocusState.Unfocused ? MiniPlayerVolume.FocusState
            : MiniPlayerMuteButton.FocusState;
        MiniPlayerPaneButtons.Visibility = open ? Visibility.Collapsed : Visibility.Visible;
        if (focused != FocusState.Unfocused)
        {
            MiniPlayerVolumeButton.Focus(focused == FocusState.Pointer ? FocusState.Programmatic : focused);
        }

        MiniPlayerVolumePanel.Visibility = open ? Visibility.Visible : Visibility.Collapsed;
        MiniPlayerVolumePanel.Opacity = open && !AnimationsEnabled ? 1 : MiniPlayerVolumePanel.Opacity;
        MiniPlayerPaneButtons.Opacity = !open && !AnimationsEnabled ? 1 : MiniPlayerPaneButtons.Opacity;
        if (AnimationsEnabled)
        {
            Cross(MiniPlayerVolumePanel, open ? 1 : 0, animate: true);
            Cross(MiniPlayerPaneButtons, open ? 0 : 1, animate: true);
        }
        else
        {
            MiniPlayerVolumePanel.Opacity = open ? 1 : 0;
            MiniPlayerPaneButtons.Opacity = open ? 0 : 1;
        }

        if (open)
        {
            MiniPlayerMuteButton.Focus(FocusState.Programmatic);
        }
    }

    // ---- Routes back ------------------------------------------------------------------------

    /// <summary>Back to the full player in the main window.</summary>
    private void OnMiniPlayerShowInGoosic(object sender, RoutedEventArgs e) => SetMiniPlayer(false);

    private void OnMiniPlayerMore(object sender, RoutedEventArgs e)
    {
        if (Model.ConfirmedTrack is not { } track)
        {
            Model.ReportStatus("Nothing is playing.");
            return;
        }

        var menu = BuildNowPlayingMenu(track, inFullPlayer: true);
        menu.Items.Insert(0, new MenuFlyoutSeparator());
        var show = new MenuFlyoutItem { Text = "Show in Goosic", Icon = new FontIcon { Glyph = "\uE740" } };
        show.Click += (_, _) => RunWhenClosed(menu, () => SetMiniPlayer(false));
        menu.Items.Insert(0, show);
        menu.ShowAt(MiniPlayerMoreButton, new FlyoutShowOptions { Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft });
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct CursorPoint
    {
        public int X;
        public int Y;
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetCursorPos(out CursorPoint point);

    private bool CursorInsideWindow()
    {
        if (!GetCursorPos(out var point))
        {
            return false;
        }

        var position = AppWindow.Position;
        var size = AppWindow.Size;
        return point.X >= position.X && point.X < position.X + size.Width
            && point.Y >= position.Y && point.Y < position.Y + size.Height;
    }
}
