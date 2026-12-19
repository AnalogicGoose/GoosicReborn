using System;
using System.Text;
using Goosic.Windows.Presentation;
using Xunit;

namespace Goosic.Windows.Tests;

public class ArtworkSignatureTests
{
    [Theory]
    [InlineData(new byte[] { 0xFF, 0xD8, 0xFF, 0xE0, 0x00 })]
    [InlineData(new byte[] { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00 })]
    [InlineData(new byte[] { 0x47, 0x49, 0x46, 0x38, 0x39, 0x61 })]
    [InlineData(new byte[] { 0x42, 0x4D, 0x00, 0x00 })]
    public void PictureFormatsAreKept(byte[] bytes) => Assert.True(ArtworkSignature.LooksLikeImage(bytes));

    [Fact]
    public void WebpAndAvifAreKept()
    {
        Assert.True(ArtworkSignature.LooksLikeImage(Encoding.ASCII.GetBytes("RIFF\0\0\0\0WEBPVP8 ")));
        Assert.True(ArtworkSignature.LooksLikeImage(Encoding.ASCII.GetBytes("\0\0\0\u001cftypavif")));
    }

    [Fact]
    public void AnErrorPageOrNothingIsNotKeptAsACover()
    {
        Assert.False(ArtworkSignature.LooksLikeImage(Encoding.UTF8.GetBytes("<!DOCTYPE html><html>")));
        Assert.False(ArtworkSignature.LooksLikeImage(Encoding.ASCII.GetBytes("RIFF\0\0\0\0WAVEfmt ")));
        Assert.False(ArtworkSignature.LooksLikeImage(ReadOnlySpan<byte>.Empty));
    }
}
