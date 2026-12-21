use super::color::score;

#[test]
fn scores_use_the_guess_as_reference_and_round_each_difference() {
    for (guess, target, points) in [
        ("D9E2FF", "C2CED2", 88),
        ("13131A", "1C3339", 84),
        ("FF0000", "229900", 48),
        ("733F1A", "7F5112", 91),
        ("149616", "CAE03B", 65),
        ("FFFFFF", "000000", 0),
        ("FF00AA", "FF00AA", 100),
        ("808080", "0000FF", 0),
    ] {
        assert_eq!(score(guess, target).unwrap(), points, "{guess} vs {target}");
    }
}

#[test]
fn palettes_distinguish_colors_and_use_up_the_pool_before_repeating() {
    use super::palette::pick;
    use std::collections::{HashMap, HashSet};
    let mut used = HashMap::new();
    let mut names = HashSet::new();
    for line in include_str!("../../backend/huey/colors.txt").lines() {
        let (hex, name) = line.split_once(' ').unwrap();
        assert!(names.insert(name.to_lowercase()));
        assert!(used.insert(hex.to_owned(), 1).is_none());
    }
    assert!(used.len() > 30_000);
    let first = pick(&HashMap::new(), &[13; 32]);
    assert_eq!(first.len(), 5);
    for (i, c) in first.iter().enumerate() {
        for other in &first[..i] {
            assert!(score(&c.hex, &other.hex).unwrap() <= 78);
        }
        used.remove(&c.hex);
    }
    let last = pick(&used, &[0; 32]);
    assert_eq!(last.len(), 5);
    for c in first {
        assert!(last.iter().any(|v| v.hex == c.hex));
    }
}

#[test]
fn daily_targets_stay_close_to_published_names() {
    use std::collections::HashMap;

    let colors: HashMap<_, _> = include_str!("../../backend/huey/colors.txt")
        .lines()
        .map(|line| {
            let (hex, name) = line.split_once(' ').unwrap();
            (name, hex)
        })
        .collect();
    for line in include_str!("../../tooling/huey-references.txt").lines() {
        let (css, rest) = line.split_once(' ').unwrap();
        let (survey, name) = rest.split_once(' ').unwrap();
        if let Some(target) = colors.get(name) {
            for guess in [css, survey].into_iter().filter(|s| *s != "-") {
                assert!(
                    score(guess, target).unwrap() >= 80,
                    "{name}: reference #{guess} vs #{target}"
                );
            }
        }
    }
}
