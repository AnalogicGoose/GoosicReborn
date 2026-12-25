using System;
using System.Threading.Tasks;
using Goosic.Windows.Presentation;
using Goosic.Windows.Service;
using Goosic.Windows.Views;
using Microsoft.UI;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;
using Windows.UI;

namespace Goosic.Windows;

public sealed partial class MainWindow : Window
{
    // ---- The Christmas greeting ---------------------------------------------------------------

    private ContentDialog? _christmas;

    private static DateOnly ChristmasToday =>
        ChristmasRules.Today(DateTime.Now, Environment.GetEnvironmentVariable("GOOSIC_TODAY"));

    /// <summary>
    /// Says Merry Christmas, once a year, as the window opens or is come back to.
    /// </summary>
    private void WireChristmas()
    {
        Activated += async (_, e) =>
        {
            if (e.WindowActivationState != WindowActivationState.Deactivated)
            {
                await GreetAsync();
            }
        };
    }

    private void ShowChristmasSetting()
    {
        ChristmasRow.Visibility = ChristmasSeparator.Visibility =
            ShellPreferences.DebugMode || ChristmasRules.GreetingOffered(ChristmasToday)
                ? Visibility.Visible
                : Visibility.Collapsed;
    }

    /// <summary>
    /// Opens the greeting when it is due and nothing else has the listener's attention. What finds
    /// something open waits for the next time the window is come back to.
    /// </summary>
    private async Task GreetAsync()
    {
        if (ChristmasRules.GreetingDue(ChristmasToday, ShellPreferences.GreetedChristmas) == 0)
        {
            return;
        }

        // The window settles and the listener's settings arrive before the greeting does.
        await Task.Delay(TimeSpan.FromMilliseconds(1200));
        var year = ChristmasRules.GreetingDue(ChristmasToday, ShellPreferences.GreetedChristmas);
        if (year == 0 || _christmas is not null || !_windowActive || _miniPlayer || !AppWindow.IsVisible
            || FullPlayer.Visibility == Visibility.Visible || RootGrid.XamlRoot is not { } root
            || VisualTreeHelper.GetOpenPopupsForXamlRoot(root).Count > 0)
        {
            return;
        }

        if (await ShowChristmasAsync(() => ShellPreferences.GreetedChristmas = year))
        {
            BridgeLog.Write("christmas greeting shown");
        }
    }

    private async void OnViewChristmas(object sender, RoutedEventArgs e) => await ShowChristmasAsync();

    /// <summary>
    /// The greeting, as a dialog of Windows' own: it takes the keyboard, ends with Escape, and
    /// cannot lie over another. Returns whether it opened.
    /// </summary>
    private async Task<bool> ShowChristmasAsync(Action? opened = null)
    {
        if (_christmas is not null || RootGrid.XamlRoot is not { } root)
        {
            return false;
        }

        var scene = new ChristmasScene();
        AutomationProperties.SetAccessibilityView(scene, AccessibilityView.Raw);
        var title = new TextBlock
        {
            Text = "Merry Christmas",
            FontSize = 48,
            FontWeight = FontWeights.Bold,
            Foreground = new SolidColorBrush(Colors.White),
            TextAlignment = TextAlignment.Center,
            TextWrapping = TextWrapping.Wrap,
        };
        AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level1);
        var wish = new TextBlock
        {
            Text = "Wherever you’re listening, we hope your day is warm, bright and full of music.",
            FontSize = 16,
            LineHeight = 24,
            MaxWidth = 380,
            Margin = new Thickness(0, 6, 0, 0),
            Foreground = new SolidColorBrush(Color.FromArgb(210, 255, 255, 255)),
            TextAlignment = TextAlignment.Center,
            TextWrapping = TextWrapping.Wrap,
        };
        var done = new Button
        {
            Content = "Back to the Music",
            Height = 36,
            Padding = new Thickness(24, 0, 24, 0),
            Margin = new Thickness(0, 18, 0, 0),
            CornerRadius = new CornerRadius(18),
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        foreach (var (state, shade) in new[] { ("", 255), ("PointerOver", 232), ("Pressed", 208) })
        {
            done.Resources["ButtonBackground" + state] =
                new SolidColorBrush(Color.FromArgb(255, (byte)shade, (byte)shade, (byte)shade));
            done.Resources["ButtonForeground" + state] = new SolidColorBrush(Colors.Black);
            done.Resources["ButtonBorderBrush" + state] = new SolidColorBrush(Colors.Transparent);
        }

        var words = new StackPanel
        {
            VerticalAlignment = VerticalAlignment.Center,
            Children = { title, wish, done },
        };
        var below = new Grid { VerticalAlignment = VerticalAlignment.Bottom, Children = { words } };
        var card = new Grid { Children = { scene, below } };

        void Fit()
        {
            // As large as the card is made for, or as the window leaves room for.
            card.Width = Math.Clamp(root.Size.Width - 64, 320, 880);
            card.Height = Math.Clamp(root.Size.Height - 64, 320, 600);
            scene.Fit(card.Width, card.Height);
            below.Height = card.Height - ChristmasScene.BoughHeight(card.Width, card.Height);
            title.FontSize = card.Width < 560 ? 36 : 48;
        }

        Fit();
        var dialog = new ContentDialog
        {
            XamlRoot = root,
            RequestedTheme = ElementTheme.Dark,
            Content = card,
        };
        AutomationProperties.SetName(dialog, title.Text);
        dialog.Resources["ContentDialogPadding"] = new Thickness(0);
        dialog.Resources["ContentDialogMaxWidth"] = 960d;
        dialog.Resources["ContentDialogMaxHeight"] = 700d;

        void Move() => scene.Move(AnimationsEnabled && _windowActive);
        void OnActivated(object sender, WindowActivatedEventArgs e) => scene.Move(
            AnimationsEnabled && e.WindowActivationState != WindowActivationState.Deactivated);
        void OnRoot(XamlRoot sender, XamlRootChangedEventArgs e) => Fit();

        done.Click += (_, _) => dialog.Hide();
        var escape = new KeyboardAccelerator { Key = VirtualKey.Escape };
        escape.Invoked += (_, e) =>
        {
            e.Handled = true;
            dialog.Hide();
        };
        card.KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden;
        card.KeyboardAccelerators.Add(escape);
        dialog.Opened += (_, _) =>
        {
            opened?.Invoke();
            done.Focus(FocusState.Programmatic);
            Move();
        };

        _christmas = dialog;
        Activated += OnActivated;
        root.Changed += OnRoot;
        try
        {
            await dialog.ShowAsync();
            return true;
        }
        catch (Exception error)
        {
            // Another dialog came first. The greeting is tried again the next time.
            BridgeLog.Write($"christmas greeting not shown: {error.Message}");
            return false;
        }
        finally
        {
            Activated -= OnActivated;
            root.Changed -= OnRoot;
            scene.Close();
            _christmas = null;
        }
    }
}
