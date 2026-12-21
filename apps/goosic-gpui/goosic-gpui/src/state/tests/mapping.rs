#[test]
fn every_winui_operation_is_mapped_once() {
    let operations = include_str!("../operations.rs");
    let declarations: &[(&str, &[u32])] = &[
        (
            "ShellViewModel.Account.cs",
            &[
                257, 347, 423, 480, 564, 830, 886, 908, 912, 923, 930, 951, 964, 979, 986, 1003,
                1025, 1062,
            ],
        ),
        ("ShellViewModel.ArtistHero.cs", &[68]),
        ("ShellViewModel.FeedNavigation.cs", &[25, 44]),
        ("ShellViewModel.Lyrics.cs", &[171, 205]),
        ("ShellViewModel.PlaylistEditing.cs", &[41, 63, 82, 123, 169]),
        (
            "ShellViewModel.Queue.cs",
            &[
                251, 596, 613, 616, 621, 625, 632, 635, 645, 663, 675, 683, 692, 702, 744, 762,
                829, 870, 881, 884, 979, 983,
            ],
        ),
        ("ShellViewModel.SavedQueue.cs", &[72, 126]),
        ("ShellViewModel.Search.cs", &[47, 63, 83]),
        (
            "ShellViewModel.Settings.cs",
            &[
                78, 153, 167, 226, 244, 251, 257, 263, 269, 275, 298, 338, 354,
            ],
        ),
        ("ShellViewModel.Sorting.cs", &[81]),
        (
            "ShellViewModel.cs",
            &[
                680, 695, 709, 737, 740, 743, 746, 903, 921, 1060, 1064, 1185, 1202, 1259, 1379,
                1410, 1428, 1458, 1598, 1644, 1796, 1895, 1971, 2004,
            ],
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
