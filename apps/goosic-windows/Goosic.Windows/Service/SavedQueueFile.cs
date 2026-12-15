using System;
using System.IO;

namespace Goosic.Windows.Service;

/// <summary>
/// Where the queue is kept between launches: <c>%LOCALAPPDATA%\Goosic\queue.json</c>.
/// </summary>
/// <remarks>
/// What the file says, which rows in it are trusted, how much of a long queue is kept and whose
/// queue it is are the shared rules in <c>goosic_shell_support::saved_queue</c>, reached through
/// <see cref="SharedQueue"/>. This is only the storage. It sits beside <c>windows-shell.json</c>
/// rather than under <c>cache</c>, since clearing a cache must not lose the queue.
/// </remarks>
internal static class SavedQueueFile
{
    private static readonly string StorePath = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Goosic", "queue.json");

    /// <summary>The saved queue's text, if there is one.</summary>
    internal static string? Read()
    {
        try
        {
            return File.Exists(StorePath) ? File.ReadAllText(StorePath) : null;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            BridgeLog.Write("saved queue: could not read: " + error.Message);
            return null;
        }
    }

    /// <summary>
    /// Replaces the saved queue, or removes it when <paramref name="text"/> is null. The text is
    /// written beside the old file and moved over it, so a crash mid-write leaves the previous
    /// queue rather than half of one.
    /// </summary>
    internal static bool Write(string? text)
    {
        try
        {
            if (text is null)
            {
                File.Delete(StorePath);
                return true;
            }

            Directory.CreateDirectory(Path.GetDirectoryName(StorePath)!);
            var staged = StorePath + ".partial";
            File.WriteAllText(staged, text);
            File.Move(staged, StorePath, overwrite: true);
            return true;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            BridgeLog.Write("saved queue: could not write: " + error.Message);
            return false;
        }
    }
}
