using System;
using System.IO;
using System.Numerics;
using System.Threading.Tasks;
using Goosic.Windows.Service;
using Microsoft.Graphics.Canvas;
using Microsoft.Graphics.Canvas.Brushes;
using Microsoft.Graphics.Canvas.UI;
using Microsoft.Graphics.Canvas.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.UI;

namespace Goosic.Windows.Views;

/// <summary>
/// The scene of the Christmas greeting: a night with lights out of focus, a frosted bough with
/// Goosic's bauble on it, and snow. The bough is a picture made for it
/// (<c>tools/christmas-artwork</c>); every place and strength of what moves follows from the time.
/// </summary>
internal sealed partial class ChristmasScene : UserControl
{
    /// <summary>The picture's width for each unit of its height.</summary>
    private const float Wide = 2400f / 1057f;

    /// <summary>What the greeting's words need below the bough.</summary>
    internal const double WordsHeight = 214;

    /// <summary>The bulbs in the picture, as parts of its width and height, printed by <c>render.rs</c>.</summary>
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

    private readonly CanvasControl _canvas = new();
    private CanvasBitmap? _picture;
    private CanvasRadialGradientBrush[] _discs = [];
    private CanvasRadialGradientBrush? _glow;
    private CanvasRadialGradientBrush? _flake;
    private CanvasRadialGradientBrush? _shade;
    private bool _moving;
    private TimeSpan? _last;

    // Begun a while ago, so the lights are not all at one point of their swell.
    private double _seconds = 40;

    internal ChristmasScene()
    {
        IsHitTestVisible = false;
        IsTabStop = false;
        HorizontalContentAlignment = Microsoft.UI.Xaml.HorizontalAlignment.Stretch;
        VerticalContentAlignment = Microsoft.UI.Xaml.VerticalAlignment.Stretch;
        Content = _canvas;
        _canvas.CreateResources += OnCreateResources;
        _canvas.Draw += OnDraw;
    }

    // A CanvasControl has no wanted size of its own. Give it the dialog's actual drawing area,
    // including when the dialog is measured in an unconstrained ContentPresenter.
    internal void Fit(double width, double height)
    {
        Width = _canvas.Width = width;
        Height = _canvas.Height = height;
    }

    // ContentDialog can unload and reload its content during presentation. Only permanently
    // detach the Win2D control once ShowAsync ends, never in the middle of that transition.
    internal void Close()
    {
        Move(false);
        _canvas.RemoveFromVisualTree();
        _picture?.Dispose();
        _picture = null;
        foreach (var disc in _discs) { disc.Dispose(); }
        _glow?.Dispose();
        _flake?.Dispose();
        _shade?.Dispose();
    }

    /// <summary>How tall the bough is in a scene of this size.</summary>
    internal static double BoughHeight(double width, double height) =>
        Math.Max(1, Math.Min(Math.Min(height * 0.62, height - WordsHeight), width * 1.5 / Wide));

    /// <summary>Starts or stops the snow and the lights. Stopped, nothing is drawn again.</summary>
    internal void Move(bool moving)
    {
        if (moving == _moving)
        {
            return;
        }

        _moving = moving;
        _last = null;
        if (moving)
        {
            CompositionTarget.Rendering += OnFrame;
        }
        else
        {
            CompositionTarget.Rendering -= OnFrame;
        }
    }

    private void OnFrame(object? sender, object args)
    {
        if (args is not RenderingEventArgs frame)
        {
            return;
        }

        // A frame that came late moves the snow no further than one that did not, or it would jump.
        if (_last is { } last)
        {
            _seconds += Math.Clamp((frame.RenderingTime - last).TotalSeconds, 0, 0.1);
        }

        _last = frame.RenderingTime;
        _canvas.Invalidate();
    }

    private void OnCreateResources(CanvasControl sender, CanvasCreateResourcesEventArgs args)
    {
        CanvasRadialGradientBrush Light(uint colour, params (float At, float Strength)[] stops) =>
            new(sender, Array.ConvertAll(stops, stop => new CanvasGradientStop
            {
                Position = stop.At,
                Color = Tint(colour, stop.Strength),
            }));

        // A lens gathers a little more light at the rim.
        _discs = Array.ConvertAll<uint, CanvasRadialGradientBrush>(
            [0xFF9A2E, 0xFF9A2E, 0xFFBE5C, 0xFFBE5C, 0x4F8DFF, 0xFF5A3C],
            colour => Light(colour, (0, 0.66f), (0.6f, 0.72f), (0.88f, 1), (1, 0)));
        _glow = Light(0xFFC676, (0, 1), (0.35f, 0.3f), (1, 0));
        _flake = Light(0xE8F0FF, (0, 1), (0.5f, 0.5f), (1, 0));
        _shade = Light(0x070B1E, (0, 1), (0.5f, 0.5f), (1, 0));
        args.TrackAsyncAction(LoadAsync(sender).AsAsyncAction());
    }

    private async Task LoadAsync(CanvasControl canvas)
    {
        try
        {
            _picture = await CanvasBitmap.LoadAsync(canvas, Path.Combine(AppContext.BaseDirectory, "Assets", "Christmas.png"));
        }
        catch (Exception error) when (!canvas.Device.IsDeviceLost(error.HResult))
        {
            // The greeting is still one without its picture.
            BridgeLog.Write($"christmas picture unavailable: {error.Message}");
        }
    }

    private void OnDraw(CanvasControl sender, CanvasDrawEventArgs args)
    {
        var to = args.DrawingSession;
        var (width, height) = ((float)sender.Size.Width, (float)sender.Size.Height);
        if (width < 1 || height < 1 || _glow is null || _flake is null || _shade is null)
        {
            return;
        }

        var tall = (float)BoughHeight(width, height);
        var bough = new Rect((width - tall * Wide) / 2, 0, tall * Wide, tall);
        var middle = new Vector2(width / 2, (tall + height) / 2);
        var reach = new Vector2(MathF.Min(width * 0.75f, 720), height - tall);

        // Nothing bright crosses the words: 0 at their middle, and 1 well clear of them.
        float Clear(Vector2 at) => Math.Clamp(((at - middle) / reach).Length() - 0.55f, 0, 0.45f) / 0.45f;

        using (var night = new CanvasLinearGradientBrush(sender, Tint(0x050A1C, 1), Tint(0x1C3478, 1)))
        {
            night.EndPoint = new Vector2(0, height);
            to.FillRectangle(0, 0, width, height, night);
        }

        // The warmth of a house, low down.
        using (var warmth = new CanvasLinearGradientBrush(sender, Tint(0xC0562A, 0.3f), Tint(0xC0562A, 0)))
        {
            warmth.StartPoint = new Vector2(0, height);
            warmth.EndPoint = new Vector2(0, height * 0.58f);
            to.FillRectangle(0, 0, width, height, warmth);
        }

        // Lights far behind, more of them low down, as a village lies.
        for (var index = 0; index < 24; index++)
        {
            var low = 1 - MathF.Pow(Chance(index, 201), 1.7f);
            var at = new Vector2(Chance(index, 200) * width, height * Between(0.2f, 1.02f, low));
            var size = Between(10, 34, MathF.Pow(Chance(index, 202), 2));
            var bright = Between(0.5f, 1, Twinkle(index, _seconds * 0.5));
            Fill(to, _discs[index % _discs.Length], at, new Vector2(size),
                Between(0.3f, 0.6f, Chance(index, 203)) * bright * Clear(at));
        }

        Snow(0, 74, (0.7f, 1.3f), (16, 27), (0.3f, 0.6f));
        if (_picture is not null)
        {
            to.DrawImage(_picture, bough, _picture.Bounds, 1, CanvasImageInterpolation.HighQualityCubic);
            to.Blend = CanvasBlend.Add;
            for (var index = 0; index < Bulbs.Length; index++)
            {
                var bright = Twinkle(index, _seconds);
                var at = new Vector2((float)(bough.X + bough.Width * Bulbs[index].X), tall * Bulbs[index].Y);
                Fill(to, _glow, at, new Vector2(tall * Between(0.075f, 0.1f, bright)), Between(0.1f, 0.6f, bright));
            }

            to.Blend = CanvasBlend.SourceOver;
        }

        // The words have to be read over whatever light is behind them.
        Fill(to, _shade, middle, reach, 0.45f);
        Snow(1, 42, (1.3f, 2.4f), (34, 54), (0.6f, 0.95f));
        Snow(2, 7, (10, 22), (70, 105), (0.2f, 0.45f));

        void Snow(uint depth, int count, (float, float) sizes, (float, float) speeds, (float, float) strengths)
        {
            for (var index = 0; index < count; index++)
            {
                float Of(uint which) => Chance(index, which + depth * 16);
                var size = Between(sizes.Item1, sizes.Item2, Of(0));
                double speed = Between(speeds.Item1, speeds.Item2, Of(1));
                // It leaves at the foot and comes in again at the top, and both lie out of sight.
                var past = size + 24;
                double fall = height + past * 2, across = width + past * 2;
                var y = (Of(3) * fall + speed * _seconds) % fall - past;
                var sway = Math.Sin(_seconds * Between(0.35f, 0.8f, Of(4)) + Of(5) * Math.Tau);
                // A breath of wind to one side, stronger for what is nearer.
                var x = (Of(6) * across + speed * 0.16 * _seconds + sway * speed * 0.3) % across;
                var at = new Vector2((float)((x < 0 ? x + across : x) - past), (float)y);
                var bright = Between(strengths.Item1, strengths.Item2, Of(2));
                if (depth > 0)
                {
                    bright *= Between(0.12f, 1, Clear(at));
                }

                if (depth == 2)
                {
                    // Past the lens, out of focus.
                    Fill(to, _flake, at, new Vector2(size), bright);
                }
                else
                {
                    to.FillCircle(at, size, Tint(0xFFFFFF, bright));
                }
            }
        }
    }

    private static void Fill(
        CanvasDrawingSession to, CanvasRadialGradientBrush brush, Vector2 at, Vector2 reach, float strength)
    {
        brush.Center = at;
        brush.RadiusX = reach.X;
        brush.RadiusY = reach.Y;
        brush.Opacity = Math.Clamp(strength, 0, 1);
        to.FillEllipse(at, reach.X, reach.Y, brush);
    }

    private static Color Tint(uint colour, float strength) => Color.FromArgb(
        (byte)MathF.Round(Math.Clamp(strength, 0, 1) * 255), (byte)(colour >> 16), (byte)(colour >> 8), (byte)colour);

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
