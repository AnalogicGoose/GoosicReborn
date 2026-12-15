using System;
using System.IO;
using System.Numerics;
using System.Threading.Tasks;
using Goosic.Windows.Service;
using Microsoft.Graphics.Canvas;
using Microsoft.Graphics.Canvas.Effects;
using Microsoft.UI.Composition;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Graphics.DirectX;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace Goosic.Windows.Views;

/// <summary>Filters a small cover once, then moves only a finished texture on the compositor.</summary>
internal sealed class FullPlayerArtworkBackdrop : Grid
{
    private const int Side = 128;
    private const float Turn = 0.29f;
    private const float DisplacementRange = Side;
    private static readonly Lazy<byte[]> DisplacementPixels = new(CreateDisplacementPixels);
    private readonly Image _base = new() { Stretch = Stretch.UniformToFill };
    private readonly Image _overlay = new() { Stretch = Stretch.UniformToFill, Opacity = 0.64 };
    private readonly RectangleGeometry _clip = new();
    private Visual? _baseVisual;
    private Visual? _overlayVisual;
    private string? _requestedFile;
    private int _request;
    private string? _cachedFile;
    private BitmapImage? _cachedTexture;
    private bool _animate;
    private bool _still;
    private bool _drifting;
    private bool _held;

    internal FullPlayerArtworkBackdrop()
    {
        IsHitTestVisible = false;
        Clip = _clip;
        Children.Add(_base);
        Children.Add(_overlay);
        Loaded += (_, _) =>
        {
            _baseVisual = ElementCompositionPreview.GetElementVisual(_base);
            // Reorient the rear layer so it contributes different colour regions.
            _baseVisual.Scale = new Vector3(-1, -1, 1);
            ElementCompositionPreview.SetIsTranslationEnabled(_overlay, true);
            _overlayVisual = ElementCompositionPreview.GetElementVisual(_overlay);
            UpdateBounds();
            UpdateMotion();
        };
        Unloaded += (_, _) =>
        {
            Update(file: null, animate: false);
            _baseVisual = null;
            _overlayVisual = null;
        };
        SizeChanged += (_, _) => UpdateBounds();
    }

    /// <param name="still">
    /// Playback is paused: the drift holds where it is and carries on from there on resume.
    /// </param>
    internal void Update(string? file, bool animate, bool still = false)
    {
        _animate = animate;
        _still = still;
        if (!string.Equals(_requestedFile, file, StringComparison.Ordinal))
        {
            _requestedFile = file;
            var request = ++_request;
            SetTexture(file is not null && file == _cachedFile ? _cachedTexture : null);
            if (file is not null && file != _cachedFile)
            {
                _ = LoadTextureAsync(file, request);
            }
        }

        UpdateMotion();
    }

    private void SetTexture(BitmapImage? texture)
    {
        _base.Source = texture;
        _overlay.Source = texture;
    }

    private void UpdateBounds()
    {
        _clip.Rect = new global::Windows.Foundation.Rect(0, 0, ActualWidth, ActualHeight);
        var width = (float)ActualWidth;
        var height = (float)ActualHeight;
        var centre = new Vector3(width / 2, height / 2, 0);
        if (_baseVisual is { } rear)
        {
            rear.CenterPoint = centre;
        }

        if (_overlayVisual is { } visual && width > 0 && height > 0)
        {
            // Allow for the diagonal sweep of each side and the travel around the off-centre pivot.
            var pivot = new Vector3(-0.22f * width, -0.19f * height, 0);
            var excursion = 2 * pivot.Length() * MathF.Sin(Turn / 2);
            var crossAxis = MathF.Sin(Turn);
            var scale = MathF.Max(1.46f, MathF.Max(
                1 + (height * crossAxis + 2 * excursion) / width,
                1 + (width * crossAxis + 2 * excursion) / height));
            visual.Scale = new Vector3(scale, scale, 1);
            visual.CenterPoint = centre + pivot / scale;
            visual.Properties.InsertVector3("Translation", pivot * (1 - 1 / scale));
        }
    }

    private void UpdateMotion()
    {
        if (_overlayVisual is not { } visual)
        {
            return;
        }

        var drift = _animate && _overlay.Source is not null;
        const string angle = nameof(Visual.RotationAngleInDegrees);
        if (drift != _drifting)
        {
            _drifting = drift;
            _held = false;
            if (!drift)
            {
                visual.StopAnimation(angle);
                visual.RotationAngleInDegrees = 0;
                return;
            }

            using var ease = visual.Compositor.CreateCubicBezierEasingFunction(new Vector2(0.42f, 0), new Vector2(0.58f, 1));
            using var animation = visual.Compositor.CreateScalarKeyFrameAnimation();
            animation.Duration = TimeSpan.FromSeconds(22);
            animation.IterationBehavior = AnimationIterationBehavior.Forever;
            animation.InsertKeyFrame(0, 0);
            animation.InsertKeyFrame(0.25f, Turn * (180 / MathF.PI), ease);
            animation.InsertKeyFrame(0.5f, 0, ease);
            animation.InsertKeyFrame(0.75f, -Turn * (180 / MathF.PI), ease);
            animation.InsertKeyFrame(1, 0, ease);
            visual.StartAnimation(angle, animation);
        }

        if (!_drifting || _held == _still)
        {
            return;
        }

        // A paused player draws nothing on a clock. Pausing the animation stops it where it is,
        // rather than turning it back to its start, and resuming carries on from the same place.
        _held = _still;
        var controller = visual.TryGetAnimationController(angle);
        if (_still)
        {
            controller?.Pause();
        }
        else
        {
            controller?.Resume();
        }
    }

    private async Task LoadTextureAsync(string file, int request)
    {
        try
        {
            using var stream = File.OpenRead(file);
            using var input = stream.AsRandomAccessStream();
            var decoder = await BitmapDecoder.CreateAsync(input);
            var scale = Side / (double)Math.Max(decoder.PixelWidth, decoder.PixelHeight);
            var width = (int)Math.Max(1, Math.Round(decoder.PixelWidth * scale));
            var height = (int)Math.Max(1, Math.Round(decoder.PixelHeight * scale));
            var pixels = await decoder.GetPixelDataAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied,
                new BitmapTransform { ScaledWidth = (uint)width, ScaledHeight = (uint)height },
                ExifOrientationMode.IgnoreExifOrientation, ColorManagementMode.ColorManageToSRgb);
            if (_request != request)
            {
                return;
            }

            var bytes = pixels.DetachPixelData();
            using var baked = await Task.Run(() => BakeAsync(bytes, width, height));
            if (_request != request)
            {
                return;
            }

            var image = new BitmapImage();
            await image.SetSourceAsync(baked);
            if (_request == request)
            {
                _cachedFile = file;
                _cachedTexture = image;
                SetTexture(image);
                UpdateMotion();
            }
        }
        catch (Exception error)
        {
            BridgeLog.Write($"full-player artwork backdrop unavailable: {error.GetType().Name}");
        }
    }

    private static async Task<InMemoryRandomAccessStream> BakeAsync(byte[] pixels, int width, int height)
    {
        using var device = CanvasDevice.GetSharedDevice();
        using var input = CanvasBitmap.CreateFromBytes(device, pixels, width, height, DirectXPixelFormat.B8G8R8A8UIntNormalized);
        using var displacement = CanvasBitmap.CreateFromBytes(device, DisplacementPixels.Value, Side, Side,
            DirectXPixelFormat.B8G8R8A8UIntNormalized);
        using var target = new CanvasRenderTarget(device, Side, Side, 96);
        var scale = Side / (float)Math.Min(width, height);
        using var fitted = new Transform2DEffect
        {
            Source = input,
            TransformMatrix = Matrix3x2.CreateScale(scale) *
                Matrix3x2.CreateTranslation((Side - width * scale) / 2, (Side - height * scale) / 2),
        };
        using var clamped = new BorderEffect
        {
            Source = fitted,
            ExtendX = CanvasEdgeBehavior.Clamp,
            ExtendY = CanvasEdgeBehavior.Clamp,
        };
        using var warp = new DisplacementMapEffect
        {
            Source = clamped,
            Displacement = displacement,
            Amount = DisplacementRange,
            XChannelSelect = EffectChannelSelect.Red,
            YChannelSelect = EffectChannelSelect.Green,
        };
        using var clipped = new CropEffect
        {
            Source = warp,
            SourceRectangle = new global::Windows.Foundation.Rect(0, 0, Side, Side),
        };
        using var blur = new GaussianBlurEffect { Source = clipped, BlurAmount = 8, BorderMode = EffectBorderMode.Hard };
        using var colour = new SaturationEffect { Source = blur, Saturation = 1.9f };
        using var bounded = new ColorMatrixEffect { Source = colour, ClampOutput = true };
        // Lift midtones and cap highlights near four fifths of full brightness, as bright as
        // Music runs its field; a ceiling near half (117) made every cover a brown wash.
        using var grade = new GammaTransferEffect
        {
            Source = bounded,
            RedAmplitude = 204f / 255,
            GreenAmplitude = 204f / 255,
            BlueAmplitude = 204f / 255,
            RedExponent = 0.85f,
            GreenExponent = 0.85f,
            BlueExponent = 0.85f,
            AlphaDisable = true,
        };
        using (var session = target.CreateDrawingSession())
        {
            session.Clear(Microsoft.UI.Colors.Black);
            session.DrawImage(grade);
        }

        var output = new InMemoryRandomAccessStream();
        try
        {
            await target.SaveAsync(output, CanvasBitmapFileFormat.Png);
            output.Seek(0);
            return output;
        }
        catch
        {
            output.Dispose();
            throw;
        }
    }

    private static byte[] CreateDisplacementPixels()
    {
        var pixels = new byte[Side * Side * 4];
        for (var y = 0; y < Side; y++)
        {
            for (var x = 0; x < Side; x++)
            {
                var dx = x + 0.5f - Side / 2f;
                var dy = y + 0.5f - Side / 2f;
                var weight = MathF.Max(0, 1 - MathF.Sqrt(dx * dx + dy * dy) / (Side * 0.66f));
                var angle = 2.9f * weight * weight;
                var sin = MathF.Sin(angle);
                var cos = MathF.Cos(angle);
                var index = (y * Side + x) * 4;
                // Direct2D reads signed offsets encoded around the midpoint of each channel.
                pixels[index + 1] = Encode(dx * sin + dy * cos - dy);
                pixels[index + 2] = Encode(dx * cos - dy * sin - dx);
                pixels[index + 3] = 255;
            }
        }

        return pixels;

        static byte Encode(float offset) => (byte)Math.Clamp(MathF.Round(255 * (0.5f + offset / DisplacementRange)), 0, 255);
    }
}
