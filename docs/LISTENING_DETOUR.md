# Listening Detour

On a song's menu, **Play as Detour** temporarily plays that one song. The existing
ordered queue stays intact, including duplicate recordings and shuffled order. When
the detour ends normally, Goosic asks the usual player to return to the original song
at its last confirmed position. The player's More menu offers **Return to My Queue**
early or **Keep This Song in Queue** to cancel the return. Explicit queue edits and
new queue choices always win. The detour is part of the GPUI development shell, not
the Windows or macOS stable native shell.

Detour needs an active, seekable song, a confirmed profile, and an ordered queue of
at most 500 songs, with repeat, sleep timer, undo, and radio inactive. It does not
offer a return through an advertisement, a pending seek, or a paused/interrupted
hearing. The official player decides whether the requested seek is possible,
including after any pre-roll. Goosic reports when playback progresses without
confirming the request; it does not repeatedly seek. A refused temporary song
returns the selection without starting another song. On a normal quit during a
detour the usual queue file keeps the original selection, not the detour; the
exact in-song position and the temporary session are not saved after quit.

Acceptance on real macOS, Windows and Linux hardware is still required. Use an
authorized synthetic stream to verify audible restoration, pre-roll and the
on-screen status, keyboard/screen reader access, and sleep or device changes.
No live playback or real account is part of the offline fixtures.
