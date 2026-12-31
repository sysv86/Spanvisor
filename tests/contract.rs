use spanvisor::{Budget, Cost, Error, Goal, Limits, Need, Plan, Verdict};

fn plan(goal: Goal, limits: Limits) -> Plan {
    let mut p = Plan::new(77, 16, goal, limits).unwrap();
    p.member(5, 2..10).unwrap();
    p.member(8, 10..16).unwrap();
    p
}

#[test]
fn only_selected_bytes_leave_a_merged_region() {
    let mut p = plan(Goal::Check, Limits::default());
    let left = p.grant(5, 2..8, Need::Checked).unwrap();
    let right = p.grant(8, 0..2, Need::Preview).unwrap();
    let a = p
        .request(&[right.window(0..2).unwrap(), left.window(2..8).unwrap()])
        .unwrap();
    let b = p.request(&[left.window(6..8).unwrap()]).unwrap();
    assert_eq!(
        p.cost(),
        Cost {
            decoded: 16,
            retained: 8,
            disclosed: 10,
            windows: 3,
            regions: 1
        }
    );
    let mut t = p.begin().unwrap();
    t.push(77, 0, b"xxyy123456ABzzzz").unwrap();
    let out = t.finish(77, Verdict::Passed).unwrap();
    assert_eq!(out.open(a).unwrap(), [b"AB".as_slice(), b"123456"]);
    assert_eq!(out.open(b).unwrap(), [b"56"]);
}

#[test]
fn never_expand_the_primary_goal_to_satisfy_a_bundle() {
    let mut p = plan(Goal::Prefix(8), Limits::default());
    let g = p.grant(5, 0..8, Need::Preview).unwrap();
    let before = p.cost();
    assert_eq!(
        p.request(&[g.window(0..3).unwrap(), g.window(3..7).unwrap()])
            .err(),
        Some(Error::WouldExtend { by: 1 })
    );
    assert_eq!(p.cost(), before);
    let strict = p.grant(5, 0..1, Need::Checked).unwrap();
    assert_eq!(
        p.request(&[strict.window(0..1).unwrap()]).err(),
        Some(Error::WouldCheck)
    );
    assert_eq!(p.cost(), before);
}

#[test]
fn gaps_and_overlapping_or_invalid_members_are_never_grantable() {
    let mut p = plan(Goal::Check, Limits::default());
    assert_eq!(p.member(8, 0..1), Err(Error::Ambiguous));
    assert_eq!(p.member(0, 1..3), Err(Error::Ambiguous));
    assert_eq!(p.member(0, 0..16), Err(Error::Ambiguous));
    assert_eq!(p.member(0, 0..u64::MAX), Err(Error::Range));
    assert_eq!(p.member(0, 1..1), Err(Error::Range));
    assert_eq!(
        p.grant(0, 0..1, Need::Preview).err(),
        Some(Error::UnknownMember)
    );
    assert_eq!(p.grant(5, 7..9, Need::Preview).err(), Some(Error::Range));
    let g = p.grant(5, 1..4, Need::Preview).unwrap();
    assert_eq!(g.window(0..1).err(), Some(Error::Denied));
    assert_eq!(g.window(1..5).err(), Some(Error::Denied));
    assert_eq!(g.window(1..1).err(), Some(Error::Range));
    p.member(0, 0..2).unwrap();
}

#[test]
fn sessions_with_the_same_source_revision_are_distinct() {
    let mut a = plan(Goal::Prefix(6), Limits::default());
    let mut b = plan(Goal::Prefix(6), Limits::default());
    let g = a.grant(5, 0..2, Need::Preview).unwrap();
    assert_eq!(
        b.request(&[g.window(0..2).unwrap()]).err(),
        Some(Error::Foreign)
    );
    let key = a.request(&[g.window(0..2).unwrap()]).unwrap();
    drop(a);
    let mut t = b.begin().unwrap();
    t.push(77, 0, b"123456").unwrap();
    assert_eq!(
        t.finish(77, Verdict::Unchecked).unwrap().open(key),
        Err(Error::Foreign)
    );
}

#[test]
fn each_budget_has_independent_accounting() {
    assert_eq!(
        Plan::new(
            1,
            20,
            Goal::Check,
            Limits {
                decoded: 19,
                ..Limits::default()
            }
        )
        .err(),
        Some(Error::Limit(Budget::Decoded))
    );
    let mut p = plan(
        Goal::Check,
        Limits {
            members: 2,
            retained: 3,
            disclosed: 6,
            windows: 4,
            ..Limits::default()
        },
    );
    assert_eq!(p.member(9, 0..1), Err(Error::Limit(Budget::Members)));
    let g = p.grant(5, 0..8, Need::Preview).unwrap();
    let window = || g.window(0..3).unwrap();
    let a = p.request(&[window()]).unwrap();
    drop(a);
    let before = p.cost();
    assert_eq!(
        p.request(&[g.window(4..6).unwrap()]).err(),
        Some(Error::Limit(Budget::Retained))
    );
    assert_eq!(p.cost(), before);
    let _b = p.request(&[window()]).unwrap();
    assert_eq!(
        p.request(&[window()]).err(),
        Some(Error::Limit(Budget::Disclosed))
    );
    assert_eq!(
        p.request(&[window(), window(), window()]).err(),
        Some(Error::Limit(Budget::Windows))
    );
    assert_eq!(p.cost().retained, 3);
    assert_eq!(p.cost().disclosed, 6);
}

#[test]
fn an_early_search_match_cannot_release_a_partial_bundle() {
    let mut p = plan(Goal::Prefix(16), Limits::default());
    let g = p.grant(5, 0..8, Need::Preview).unwrap();
    let all = p
        .request(&[g.window(0..2).unwrap(), g.window(4..8).unwrap()])
        .unwrap();
    let small = p.request(&[g.window(0..2).unwrap()]).unwrap();
    let mut t = p.begin().unwrap();
    t.push(77, 0, b"--ABcdE").unwrap();
    let out = t.stop_preview(77).unwrap();
    assert_eq!(out.open(all), Err(Error::NotReached));
    assert_eq!(out.open(small).unwrap(), [b"AB"]);
    assert_eq!((out.cost().decoded, out.cost().retained), (7, 3));
}

#[test]
fn no_output_for_failed_or_missing_integrity() {
    for verdict in [Verdict::Failed, Verdict::Unchecked] {
        let mut p = plan(Goal::Check, Limits::default());
        let g = p.grant(5, 0..8, Need::Preview).unwrap();
        let _ticket = p.request(&[g.window(0..8).unwrap()]).unwrap();
        let mut t = p.begin().unwrap();
        t.push(77, 0, &[42; 16]).unwrap();
        assert_eq!(t.finish(77, verdict).err(), Some(Error::Integrity));
    }
    assert_eq!(
        plan(Goal::Check, Limits::default())
            .begin()
            .unwrap()
            .stop_preview(77)
            .err(),
        Some(Error::Integrity)
    );
    assert_eq!(
        plan(Goal::Prefix(0), Limits::default())
            .begin()
            .unwrap()
            .finish(77, Verdict::Passed)
            .err(),
        Some(Error::Integrity)
    );
}

#[test]
fn stale_or_discontinuous_input_is_terminal() {
    for (rev, pos, data, err) in [
        (76, 1, &b"a"[..], Error::Stale),
        (77, 0, b"b", Error::Sequence),
        (77, 2, b"c", Error::Sequence),
        (77, 1, b"de", Error::Sequence),
    ] {
        let mut t = plan(Goal::Prefix(2), Limits::default()).begin().unwrap();
        t.push(77, 0, b"z").unwrap();
        assert_eq!(t.push(rev, pos, data), Err(err));
        assert_eq!(t.push(77, 1, b"b"), Err(Error::Aborted));
        assert_eq!(t.finish(77, Verdict::Unchecked).err(), Some(Error::Aborted));
    }
}

#[test]
fn short_read_and_revision_change_on_finish_fail() {
    let new = || plan(Goal::Prefix(5), Limits::default()).begin().unwrap();
    assert_eq!(
        new().finish(77, Verdict::Unchecked).err(),
        Some(Error::Sequence)
    );
    let mut t = new();
    t.push(77, 0, b"abcde").unwrap();
    assert_eq!(t.finish(78, Verdict::Unchecked).err(), Some(Error::Stale));
}

#[test]
fn no_large_allocations_for_late_members() {
    let mut p = Plan::new(1, u64::MAX, Goal::Prefix(8), Limits::default()).unwrap();
    p.member(0, u64::MAX - 10..u64::MAX).unwrap();
    let g = p.grant(0, 0..10, Need::Preview).unwrap();
    assert_eq!(
        p.request(&[g.window(9..10).unwrap()]).err(),
        Some(Error::WouldExtend { by: u64::MAX - 8 })
    );
    assert_eq!(p.cost().retained, 0);
    assert_eq!(
        Plan::new(1, 4, Goal::Prefix(5), Limits::default()).err(),
        Some(Error::Range)
    );
}

#[test]
fn randomized_range_union_matches_a_byte_mask_under_fragmentation() {
    // Repeatable differential check. No test-time dependencies.
    let bytes: Vec<u8> = (0..251).collect();
    let mut seed = 142857u64;
    let mut rnd = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize % n
    };
    for _ in 0..2048 {
        let mut p = Plan::new(1, 251, Goal::Check, Limits::default()).unwrap();
        p.member(0, 0..251).unwrap();
        let g = p.grant(0, 0..251, Need::Checked).unwrap();
        let mut mask = [false; 251];
        let mut expected = vec![];
        for _ in 0..1 + rnd(28) {
            let left = rnd(251);
            let right = left + 1 + rnd(251 - left);
            mask[left..right].fill(true);
            let key = p
                .request(&[g.window(left as u64..right as u64).unwrap()])
                .unwrap();
            expected.push((key, &bytes[left..right]));
        }
        assert_eq!(p.cost().retained, mask.into_iter().filter(|&b| b).count());
        assert_eq!(
            p.cost().disclosed,
            expected.iter().map(|(_, b)| b.len()).sum::<usize>()
        );
        let mut tap = p.begin().unwrap();
        let mut off = 0;
        while off < 251 {
            let end = (off + 1 + rnd(48)).min(251);
            tap.push(1, off as u64, &[]).unwrap();
            tap.push(1, off as u64, &bytes[off..end]).unwrap();
            off = end;
        }
        let out = tap.finish(1, Verdict::Passed).unwrap();
        for (key, want) in expected {
            assert_eq!(out.open(key).unwrap(), [want]);
        }
    }
}

#[test]
fn empty_prefix_and_unobserved_regions_need_no_capture_buffer() {
    let p = Plan::new(
        7,
        u64::MAX,
        Goal::Prefix(0),
        Limits {
            retained: 0,
            disclosed: 0,
            windows: 0,
            ..Limits::default()
        },
    )
    .unwrap();
    let mut tap = p.begin().unwrap();
    tap.push(7, 0, &[]).unwrap();
    let delivery = tap.finish(7, Verdict::Unchecked).unwrap();
    assert_eq!(delivery.cost(), Cost::default());
}

#[test]
fn extreme_offsets_are_checked_without_truncation() {
    let mut p = Plan::new(
        7,
        u64::MAX,
        Goal::Prefix(u64::MAX),
        Limits {
            decoded: u64::MAX,
            retained: 2,
            disclosed: 2,
            ..Limits::default()
        },
    )
    .unwrap();
    p.member(1, u64::MAX - 2..u64::MAX).unwrap();
    let grant = p.grant(1, 0..2, Need::Preview).unwrap();
    let ticket = p.request(&[grant.window(0..2).unwrap()]).unwrap();
    assert_eq!(p.cost().retained, 2);
    let delivery = p.begin().unwrap().stop_preview(7).unwrap();
    assert_eq!(delivery.open(ticket), Err(Error::NotReached));
}

#[test]
fn disjoint_partial_regions_never_shift_redeemed_offsets() {
    let mut p = Plan::new(7, 20, Goal::Prefix(20), Limits::default()).unwrap();
    p.member(1, 0..20).unwrap();
    let g = p.grant(1, 0..20, Need::Preview).unwrap();
    let first = p
        .request(&[g.window(2..4).unwrap(), g.window(9..11).unwrap()])
        .unwrap();
    let later = p.request(&[g.window(15..19).unwrap()]).unwrap();
    let partial = p.request(&[g.window(9..12).unwrap()]).unwrap();
    let mut t = p.begin().unwrap();
    t.push(7, 0, b"0123456789A").unwrap();
    let out = t.stop_preview(7).unwrap();
    assert_eq!(out.open(first).unwrap(), [b"23", b"9A"]);
    assert_eq!(out.open(later), Err(Error::NotReached));
    assert_eq!(out.open(partial), Err(Error::NotReached));
    assert_eq!(out.cost().retained, 4);
}
