//! Files that people import may hold anything: reading one never panics,
//! and what is taken works.

use sentinel_profiles::Library;
use sentinel_simdevice::nonsense::{Dice, garble, rounds};

#[test]
fn broken_profiles_are_refused_and_nothing_else() {
    let shipped: Vec<&str> = Library::new([])
        .expect("ours work")
        .all()
        .filter_map(|(p, _)| Library::shipped_source(&p.id))
        .collect();
    let mut taken = 0;
    for seed in 0..rounds(250) {
        let mut dice = Dice::new(seed);
        let mut file = shipped[dice.below(shipped.len())].as_bytes().to_vec();
        garble(&mut file, &mut dice);
        // Under an id of its own, or it would be refused for that alone.
        let file = String::from_utf8_lossy(&file).replacen("\nid: ", "\nid: my-", 1);
        if let Ok(library) = Library::new([file.as_str()]) {
            taken += 1;
            library.pick(None, "Nonsense", &[]);
        }
    }
    // Most small changes are in a comment or a text.
    let all = rounds(250);
    assert!(taken > all / 10 && taken < all, "{taken}");
}

#[test]
fn passwords_of_devices_are_not_for_checks() {
    let profile = |facts: &str, value: &str| {
        format!(
            "format: 1\nid: x\nname: X\nfacts: {{ {facts} }}\nchecks:\n  a: {{ name: 'A {{label}}', metric: a, snmp: {{ value: {value} }} }}\n"
        )
    };
    let why = |p: &str| Library::new([p]).err().map(|e| e.to_string()).unwrap_or_default();
    let fine = "1.3.6.1.4.1.32473.1";
    assert_eq!(why(&profile("", fine)), "");
    assert!(why(&profile("", "1.3.6.1.6.3.18.1.1.1.2")).contains("passwords"));
    assert!(why(&profile("os: [{ first: 1.3.6.1.2.1.47.1.2.1.1.4 }]", fine)).contains("passwords"));
}
