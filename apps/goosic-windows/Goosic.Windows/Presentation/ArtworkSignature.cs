using System;

namespace Goosic.Windows.Presentation;

/// <summary>Whether downloaded bytes are a picture at all, before they are kept.</summary>
/// <remarks>
/// The Linux shell writes only what decodes. Windows decodes on the UI thread, so the loader keeps
/// a body only when it starts like a picture format Windows reads, and the decode itself settles
/// the rest. Without this an error page served with a success status was cached as a cover and
/// failed on every visit.
/// </remarks>
public static class ArtworkSignature
{
    private static ReadOnlySpan<byte> Jpeg => new byte[] { 0xFF, 0xD8, 0xFF };
    private static ReadOnlySpan<byte> Png => new byte[] { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A };

    /// <summary>JPEG, PNG, GIF, WebP, BMP, or an ISO media file such as AVIF or HEIF.</summary>
    public static bool LooksLikeImage(ReadOnlySpan<byte> bytes) =>
        bytes.StartsWith(Jpeg)
        || bytes.StartsWith(Png)
        || bytes.StartsWith("GIF8"u8)
        || (bytes.Length >= 12 && bytes.StartsWith("RIFF"u8) && bytes[8..12].SequenceEqual("WEBP"u8))
        || bytes.StartsWith("BM"u8)
        || (bytes.Length >= 12 && bytes[4..8].SequenceEqual("ftyp"u8));
}
