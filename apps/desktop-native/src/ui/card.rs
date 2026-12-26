//! The letters that stand for a picture.
pub fn initials(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .take(2)
        .filter_map(|part| part.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() {
        "?".into()
    } else {
        letters
    }
}

#[test]
fn avatar_fallback_uses_two_words() {
    assert_eq!(initials(" ali  khan test"), "AK");
    assert_eq!(initials("  "), "?");
}
