#[test]
fn every_winui_operation_is_mapped_once() {
    // The rest of WinUI's operations are the web host's (which decides a substitute song), the
    // player's, or have no counterpart here.
    let operations = concat!(
        include_str!("../accounts.rs"),
        include_str!("../library.rs"),
        include_str!("../lyrics.rs"),
        include_str!("../operations.rs"),
        include_str!("../preferences.rs"),
    );
    let declarations: &[(&str, &[u32])] = &[
        (
            "ShellViewModel.Account.cs",
            &[
                257, 347, 423, 480, 564, 830, 886, 908, 912, 923, 930, 951, 964, 979, 986, 1003,
                1025, 1062,
            ],
        ),
        ("ShellViewModel.FeedNavigation.cs", &[44]),
        ("ShellViewModel.PlaylistEditing.cs", &[123, 169]),
        (
            "ShellViewModel.Queue.cs",
            &[
                251, 596, 613, 616, 621, 625, 635, 645, 663, 675, 683, 692, 702, 744, 829, 870,
                884, 979, 983,
            ],
        ),
        ("ShellViewModel.SavedQueue.cs", &[72, 126]),
        ("ShellViewModel.Search.cs", &[47, 63, 83]),
        (
            "ShellViewModel.Settings.cs",
            &[153, 167, 226, 244, 251, 257, 263, 269, 275],
        ),
        (
            "ShellViewModel.cs",
            &[903, 1064, 1185, 1259, 1428, 1458, 1598, 1644, 1796, 1971],
        ),
    ];
    for (file, lines) in declarations {
        for line in *lines {
            let marker = format!("{file}:{line}");
            let count = operations
                .match_indices(&marker)
                .filter(|(offset, _)| {
                    !operations
                        .as_bytes()
                        .get(offset + marker.len())
                        .is_some_and(u8::is_ascii_digit)
                })
                .count();
            assert_eq!(count, 1, "{marker} must occur exactly once");
        }
    }
}
