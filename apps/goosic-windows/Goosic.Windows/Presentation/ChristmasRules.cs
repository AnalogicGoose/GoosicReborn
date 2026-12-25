using System;
using System.Globalization;
using System.Runtime.InteropServices;

namespace Goosic.Windows.Presentation;

/// <summary>
/// When Goosic says Merry Christmas, answered by <c>goosic-shell-support</c>, which the Mac asks too.
/// </summary>
public static class ChristmasRules
{
    private const string Library = "goosic_shell_support_ffi";

    [DllImport(Library, EntryPoint = "goosic_christmas_greeting_due")]
    private static extern int GreetingDueRaw(int year, byte month, byte day, int lastGreeted);

    [DllImport(Library, EntryPoint = "goosic_christmas_greeting_offered")]
    [return: MarshalAs(UnmanagedType.I1)]
    private static extern bool GreetingOfferedRaw(int year, byte month, byte day);

    /// <summary>The year to remember once the greeting has opened by itself, or 0 when it is not due.</summary>
    public static int GreetingDue(DateOnly today, int lastGreeted) =>
        GreetingDueRaw(today.Year, (byte)today.Month, (byte)today.Day, lastGreeted);

    /// <summary>Whether the settings offer the greeting.</summary>
    public static bool GreetingOffered(DateOnly today) =>
        GreetingOfferedRaw(today.Year, (byte)today.Month, (byte)today.Day);

    /// <summary>Today, or the day <paramref name="named"/> gives as 2026-12-25, for development.</summary>
    public static DateOnly Today(DateTime now, string? named) =>
        DateOnly.TryParseExact(named, "yyyy-MM-dd", CultureInfo.InvariantCulture, DateTimeStyles.None, out var day)
            ? day
            : DateOnly.FromDateTime(now);
}
