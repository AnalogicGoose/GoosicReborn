using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Numerics;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using Windows.Foundation;
using Windows.UI;

namespace Goosic.Windows.Views;

/// <summary>Goosic's own bough, a winter sky and snow, using the same native XAML compositor
/// as the dialog text. The complete picture remains visible even before the first animated frame.</summary>
internal sealed partial class ChristmasScene : Grid
{
    private const double Wide = 2400d / 1057d;
    internal const double WordsHeight = 214;

    private static readonly Vector2[] Bulbs =
    [
        new(0.4492f, 0.0412f),
        new(0.4134f, 0.0170f),
        new(0.3793f, 0.1381f),
        new(0.3425f, 0.0461f),
        new(0.3057f, 0.1219f),
        new(0.2713f, 0.1719f),
        new(0.2403f, 0.1188f),
        new(0.2050f, 0.2613f),
        new(0.1676f, 0.2210f),
        new(0.1340f, 0.2610f),
        new(0.1055f, 0.3889f),
        new(0.5490f, -0.0073f),
        new(0.5878f, 0.0603f),
        new(0.6252f, 0.0863f),
        new(0.6599f, 0.0272f),
        new(0.6957f, 0.1535f),
        new(0.7335f, 0.0911f),
        new(0.7685f, 0.1231f),
        new(0.7994f, 0.2261f),
        new(0.8304f, 0.1522f),
        new(0.8680f, 0.2749f),
        new(0.9019f, 0.2873f),
        new(0.4627f, -0.0223f),
        new(0.4170f, 0.1398f),
        new(0.3690f, 0.1039f),
        new(0.3216f, 0.1908f),
        new(0.2770f, 0.3426f),
        new(0.5529f, 0.0144f),
        new(0.5981f, 0.1172f),
        new(0.6405f, 0.0702f),
        new(0.6863f, 0.2295f),
        new(0.7309f, 0.2575f),
    ];

    private readonly Canvas _back = new();
    private readonly Canvas _front = new();
    private readonly Image _bough = new()
    {
        Source = new BitmapImage(new Uri("ms-appx:///Assets/Christmas.png")),
        HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Top,
        Stretch = Stretch.Uniform,
    };
    private readonly List<(Ellipse Dot, double X, double Y, double Radius, double Strength)> _lights = [];
    private readonly List<Ellipse> _bulbs = [];
    private readonly List<(Ellipse Shape, TranslateTransform Shift, double Radius, double Speed,
        double X, double Y, double Sway, double Phase, double Alpha, int Depth)> _snow = [];
    private readonly DispatcherQueueTimer _timer;
    private readonly RectangleGeometry _clip = new();
    private long _last;
    private double _seconds = 40;
    private bool _closed;

    internal ChristmasScene()
    {
        IsHitTestVisible = false;
        Clip = _clip;
        Background = new LinearGradientBrush
        {
            StartPoint = new Point(0.5, 0), EndPoint = new Point(0.5, 1),
            GradientStops =
            {
                new GradientStop { Offset = 0, Color = Tint(0x050A1C) },
                new GradientStop { Offset = 0.61, Color = Tint(0x162753) },
                new GradientStop { Offset = 1, Color = Tint(0x4B3E60) },
            },
        };
        Children.Add(_back);
        Children.Add(_bough);
        Children.Add(_front);

        uint[] colours = [0xFF9A2E, 0xFF9A2E, 0xFFBE5C, 0xFFBE5C, 0x4F8DFF, 0xFF5A3C];
        for (var i = 0; i < 24; ++i)
        {
            var radius = Between(10, 34, MathF.Pow(Chance(i, 202), 2));
            var dot = Disc(_back, radius, new SolidColorBrush(Tint(colours[i % colours.Length])));
            _lights.Add((dot, Chance(i, 200), Between(0.2f, 1.02f, 1 - MathF.Pow(Chance(i, 201), 1.7f)),
                radius, Between(0.12f, 0.33f, Chance(i, 203))));
        }
        var halo = Soft(0xFFC676);
        foreach (var unused in Bulbs) { _bulbs.Add(Disc(_front, 1, halo)); }
        AddSnow(_back, 74, 0, 0.7f, 1.3f, 16, 27, 0.30f, 0.60f);
        AddSnow(_front, 42, 1, 1.3f, 2.4f, 34, 54, 0.60f, 0.95f);
        AddSnow(_front, 7, 2, 10, 22, 70, 105, 0.20f, 0.45f);
        _timer = DispatcherQueue.CreateTimer();
        _timer.Interval = TimeSpan.FromMilliseconds(1000d / 30);
        _timer.Tick += OnFrame;
    }

    internal static double BoughHeight(double width, double height) =>
        Math.Max(1, Math.Min(Math.Min(height * 0.62, height - WordsHeight), width * 1.5 / Wide));

    internal void Fit(double width, double height)
    {
        Width = _back.Width = _front.Width = width;
        Height = _back.Height = _front.Height = height;
        _clip.Rect = new Rect(0, 0, width, height);
        var tall = BoughHeight(width, height);
        _bough.Width = tall * Wide;
        _bough.Height = tall;
        for (var i = 0; i < _lights.Count; ++i)
        {
            var l = _lights[i];
            Canvas.SetLeft(l.Dot, l.X * width - l.Radius);
            Canvas.SetTop(l.Dot, l.Y * height - l.Radius);
        }
        for (var i = 0; i < _bulbs.Count; ++i)
        {
            var halo = _bulbs[i];
            var radius = tall * 0.082;
            halo.Width = halo.Height = 2 * radius;
            Canvas.SetLeft(halo, (width - _bough.Width) / 2 + _bough.Width * Bulbs[i].X - radius);
            Canvas.SetTop(halo, tall * Bulbs[i].Y - radius);
        }
        Paint();
    }

    internal void Move(bool moving)
    {
        if (_closed || moving == _timer.IsRunning) { return; }
        if (moving) { _last = Stopwatch.GetTimestamp(); _timer.Start(); }
        else { _timer.Stop(); }
    }

    internal void Close()
    {
        _closed = true;
        _timer.Stop();
        _timer.Tick -= OnFrame;
    }

    private void OnFrame(DispatcherQueueTimer sender, object args)
    {
        var now = Stopwatch.GetTimestamp();
        _seconds += Math.Clamp(Stopwatch.GetElapsedTime(_last, now).TotalSeconds, 0, 0.1);
        _last = now;
        Paint();
    }

    private void Paint()
    {
        if (!(Width > 0 && Height > 0)) { return; }
        var bough = BoughHeight(Width, Height);
        var mid = (bough + Height) / 2;
        double Clear(double x, double y)
        {
            var dx = (x - Width / 2) / Math.Min(Width * 0.75, 720);
            var dy = (y - mid) / (Height - bough);
            return Math.Clamp((Math.Sqrt(dx * dx + dy * dy) - 0.55) / 0.45, 0, 1);
        }
        for (var i = 0; i < _lights.Count; ++i)
        {
            var l = _lights[i];
            l.Dot.Opacity = l.Strength * (0.55 + 0.45 * Twinkle(i, _seconds * 0.5))
                * Clear(l.X * Width, l.Y * Height);
        }
        for (var i = 0; i < _bulbs.Count; ++i) { _bulbs[i].Opacity = 0.10 + 0.48 * Twinkle(i, _seconds); }
        foreach (var f in _snow)
        {
            var past = f.Radius + 24;
            var fall = Height + 2 * past;
            var across = Width + 2 * past;
            var y = (f.Y * fall + f.Speed * _seconds) % fall - past;
            var x = (f.X * across + f.Speed * 0.16 * _seconds + Math.Sin(_seconds * f.Sway + f.Phase) * f.Speed * 0.30) % across;
            if (x < 0) { x += across; }
            x -= past;
            // Render transforms move the existing shapes; they do not trigger modal layout per frame.
            f.Shift.X = x - f.Radius;
            f.Shift.Y = y - f.Radius;
            f.Shape.Opacity = f.Alpha * (f.Depth == 0 ? 1 : 0.12 + 0.88 * Clear(x, y));
        }
    }

    private void AddSnow(Canvas layer, int count, int depth, float radiusMin, float radiusMax,
        float speedMin, float speedMax, float alphaMin, float alphaMax)
    {
        Brush fill = depth == 2 ? Soft(0xE8F0FF) : new SolidColorBrush(Tint(0xFFFFFF));
        for (var i = 0; i < count; ++i)
        {
            float Sample(uint seed) => Chance(i, seed + (uint)depth * 16);
            var radius = Between(radiusMin, radiusMax, Sample(0));
            var shift = new TranslateTransform();
            var flake = Disc(layer, radius, fill);
            flake.RenderTransform = shift;
            _snow.Add((flake, shift, radius, Between(speedMin, speedMax, Sample(1)),
                Sample(6), Sample(3), Between(0.35f, 0.8f, Sample(4)), Sample(5) * Math.Tau,
                Between(alphaMin, alphaMax, Sample(2)), depth));
        }
    }

    private static Ellipse Disc(Canvas layer, double radius, Brush fill)
    {
        var shape = new Ellipse { Width = radius * 2, Height = radius * 2, Fill = fill };
        layer.Children.Add(shape);
        return shape;
    }

    private static RadialGradientBrush Soft(uint colour) => new()
    {
        GradientStops =
        {
            new GradientStop { Offset = 0, Color = Tint(colour) },
            new GradientStop { Offset = 0.40, Color = Tint(colour, 115) },
            new GradientStop { Offset = 1, Color = Tint(colour, 0) },
        },
    };

    private static Color Tint(uint rgb, byte alpha = 255) =>
        Color.FromArgb(alpha, (byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb);

    /// <summary>How bright a light is, from 0 to 1: a slow swell of its own, never a blink.</summary>
    private static float Twinkle(int index, double seconds)
    {
        var slow = Math.Sin(seconds * Between(0.5f, 1.1f, Chance(index, 64)) + Chance(index, 65) * Math.Tau);
        var quick = Math.Sin(seconds * 1.9 + Chance(index, 66) * Math.Tau);
        return (float)(0.5 + 0.5 * (slow * 0.6 + quick * 0.4));
    }

    private static float Between(float from, float to, float part) => from + (to - from) * part;

    /// <summary>A number between 0 and 1 that is always the same for the same two.</summary>
    private static float Chance(int of, uint which)
    {
        unchecked
        {
            var n = (uint)of * 0x9E3779B1 + which * 0x85EBCA77;
            n = (n ^ (n >> 15)) * 0x2C1B3C6D;
            n = (n ^ (n >> 12)) * 0x297A2D39;
            return ((n ^ (n >> 15)) >> 8) / (float)(1 << 24);
        }
    }
}
